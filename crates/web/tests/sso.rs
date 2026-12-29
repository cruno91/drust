#![allow(clippy::unwrap_used)]

mod common;
#[path = "../../auth/tests/common/mock_oidc.rs"]
mod mock_oidc;

use axum::http::StatusCode;
use mock_oidc::{CLIENT_ID, CLIENT_SECRET, Identity, Mock, Tricks};
use rustpal_auth::{
    NewUser, User, UserId,
    oidc::{Provider, ProviderSettings},
};
use rustpal_core::SecretKey;
use serde_json::{Value, json};
use sqlx::PgPool;

use common::{Client, KEY, PASSWORD, Reply};

fn identity(subject: &'static str, email: Option<&'static str>, verified: bool) -> Identity {
    Identity {
        subject,
        email,
        email_verified: verified,
        name: Some("ada"),
    }
}

async fn provider(db: &PgPool, mock: &Mock) {
    let settings = ProviderSettings {
        id: "work",
        label: "Work account",
        issuer: &mock.issuer,
        client_id: CLIENT_ID,
        client_secret: Some(CLIENT_SECRET),
        enabled: true,
        link_by_email: true,
    };
    Provider::save(db, &SecretKey::parse(KEY).unwrap(), &settings)
        .await
        .unwrap();
}

async fn person(db: &PgPool, name: &str, email: &str) -> UserId {
    let user = NewUser {
        name,
        email: Some(email),
        password: PASSWORD,
        roles: &[],
        active: true,
        unverified: false,
    };
    User::create_with(db, user).await.unwrap()
}

async fn set_registration(db: &PgPool, mode: &str) {
    sqlx::query!(
        "UPDATE config SET data = jsonb_set(data, '{registration}', to_jsonb($1::text))
        WHERE name = 'accounts'",
        mode
    )
    .execute(db)
    .await
    .unwrap();
}

/// Goes to the provider and comes back as `who`. Returns what the callback said.
async fn through_provider(
    client: &Client,
    mock: &Mock,
    start: &str,
    who: Identity,
    tricks: Tricks,
) -> Reply {
    let started = client.get(start).await;
    assert_eq!(started.status, StatusCode::SEE_OTHER, "{}", started.body);
    let cookie = started.cookie("sso_state").unwrap();
    let (code, state) = mock.sign_in(&started.location.unwrap(), who, tricks);
    assert_eq!(cookie, format!("sso_state={state}"));
    let browser = client.with_extra_cookie(&cookie);
    browser
        .get(&format!(
            "/user/sso/work/callback?code={code}&state={state}"
        ))
        .await
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn the_login_page_offers_the_providers_that_are_on(db: PgPool) {
    let mock = Mock::start().await;
    let site = Client::site(&db, true).await;
    provider(&db, &mock).await;
    let props = site.get("/user/login").await.props();
    assert_eq!(
        props["providers"],
        json!([{ "id": "work", "label": "Work account" }])
    );
    // Without SECRET_KEY nothing can be unsealed, so nothing is offered.
    let without = Client::site(&db, false).await;
    assert_eq!(
        without.get("/user/login").await.props()["providers"],
        json!([])
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn starting_sends_the_person_to_the_provider_and_keeps_the_state_in_a_cookie(db: PgPool) {
    let mock = Mock::start().await;
    let site = Client::site(&db, true).await;
    provider(&db, &mock).await;
    let started = site.get("/user/sso/work").await;
    assert_eq!(started.status, StatusCode::SEE_OTHER);
    let location = started.location.unwrap();
    assert!(location.starts_with(&mock.issuer), "{location}");
    assert!(location.contains("code_challenge_method=S256"));
    assert!(location.contains("nonce="));
    let cookie = started
        .cookies
        .iter()
        .find(|c| c.starts_with("sso_state="))
        .unwrap();
    assert!(
        cookie.contains("HttpOnly") && cookie.contains("Secure") && cookie.contains("SameSite=Lax")
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn an_account_with_the_verified_email_is_logged_in_and_skips_the_local_code(db: PgPool) {
    let mock = Mock::start().await;
    let site = Client::site(&db, true).await;
    provider(&db, &mock).await;
    let id = person(&db, "ada", "ada@example.com").await;
    sqlx::query!(
        "INSERT INTO user_totp (user_id, secret, confirmed_at) VALUES ($1, '\\x00', now())",
        id.0
    )
    .execute(&db)
    .await
    .unwrap();
    // Accounts with two-factor login are only linked by their owner.
    sqlx::query!(
        "INSERT INTO user_identity (provider, subject, user_id) VALUES ('work', 'sub-ada', $1)",
        id.0
    )
    .execute(&db)
    .await
    .unwrap();

    let reply = through_provider(
        &site,
        &mock,
        "/user/sso/work",
        identity("sub-ada", Some("ada@example.com"), true),
        Tricks::default(),
    )
    .await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER);
    assert_eq!(reply.location.as_deref(), Some("/"));
    let session = reply.cookie("session").unwrap();
    assert!(
        reply
            .cookies
            .iter()
            .any(|c| c.starts_with("session=") && c.contains("HttpOnly"))
    );
    let ada = site.with_cookie(&session);
    assert_eq!(ada.get("/user/account").await.status, StatusCode::OK);
    let token = session.trim_start_matches("session=");
    assert!(User::is_sso_session(&db, token).await.unwrap());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn people_who_signed_in_through_a_provider_are_not_sent_to_set_up_two_factor(db: PgPool) {
    let mock = Mock::start().await;
    let site = Client::site(&db, true).await;
    provider(&db, &mock).await;
    person(&db, "ada", "ada@example.com").await;
    sqlx::query!(
        "UPDATE config SET data = jsonb_set(data, '{two_factor_roles}', '[\"authenticated\"]') WHERE name = 'accounts'"
    )
    .execute(&db)
    .await
    .unwrap();
    // With a password they would be sent to set it up.
    let local = site.log_in("ada").await;
    assert_eq!(
        local.get("/user/account").await.status,
        StatusCode::SEE_OTHER
    );

    let reply = through_provider(
        &site,
        &mock,
        "/user/sso/work",
        identity("sub-ada", Some("ada@example.com"), true),
        Tricks::default(),
    )
    .await;
    let ada = site.with_cookie(&reply.cookie("session").unwrap());
    assert_eq!(ada.get("/user/account").await.status, StatusCode::OK);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn every_failure_gives_the_same_page_and_no_session(db: PgPool) {
    let mock = Mock::start().await;
    let site = Client::site(&db, true).await;
    provider(&db, &mock).await;
    person(&db, "ada", "ada@example.com").await;

    let message = |reply: &Reply| {
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
        assert!(reply.cookie("session").is_none());
        reply.props()["message"].clone()
    };
    // An unverified address, closed registration, a wrong nonce and no cookie.
    let unverified = through_provider(
        &site,
        &mock,
        "/user/sso/work",
        identity("sub-1", Some("ada@example.com"), false),
        Tricks::default(),
    )
    .await;
    let closed = through_provider(
        &site,
        &mock,
        "/user/sso/work",
        identity("sub-2", Some("new@example.com"), true),
        Tricks::default(),
    )
    .await;
    let nonce = Tricks {
        nonce: Some("other".into()),
        ..Tricks::default()
    };
    let wrong_nonce = through_provider(
        &site,
        &mock,
        "/user/sso/work",
        identity("sub-3", Some("ada@example.com"), true),
        nonce,
    )
    .await;
    let started = site.get("/user/sso/work").await;
    let (code, state) = mock.sign_in(
        &started.location.unwrap(),
        identity("sub-4", Some("ada@example.com"), true),
        Tricks::default(),
    );
    let no_cookie = site
        .get(&format!(
            "/user/sso/work/callback?code={code}&state={state}"
        ))
        .await;
    let refused = site
        .get("/user/sso/work/callback?error=access_denied")
        .await;

    let first = message(&unverified);
    assert!(first.as_str().unwrap().starts_with("Sign-in did not work"));
    for reply in [&closed, &wrong_nonce, &no_cookie, &refused] {
        assert_eq!(message(reply), first);
    }
    let users = sqlx::query_scalar!(r#"SELECT count(*) AS "n!" FROM users"#)
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(users, 2); // the administrator and ada
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn new_accounts_are_made_when_registration_is_open(db: PgPool) {
    let mock = Mock::start().await;
    let site = Client::site(&db, true).await;
    provider(&db, &mock).await;
    set_registration(&db, "visitors").await;
    let reply = through_provider(
        &site,
        &mock,
        "/user/sso/work",
        identity("sub-new", Some("new@example.com"), true),
        Tricks::default(),
    )
    .await;
    assert_eq!(reply.location.as_deref(), Some("/"));
    let new = site.with_cookie(&reply.cookie("session").unwrap());
    assert_eq!(
        new.get("/user/account").await.props()["email"],
        "new@example.com"
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn accounts_that_need_approval_are_made_but_cannot_log_in_yet(db: PgPool) {
    let mock = Mock::start().await;
    let site = Client::site(&db, true).await;
    provider(&db, &mock).await;
    set_registration(&db, "visitors_with_approval").await;
    let reply = through_provider(
        &site,
        &mock,
        "/user/sso/work",
        identity("sub-new", Some("new@example.com"), true),
        Tricks::default(),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK);
    assert!(reply.cookie("session").is_none());
    assert_eq!(reply.props()["heading"], "Account created");
    let again = through_provider(
        &site,
        &mock,
        "/user/sso/work",
        identity("sub-new", Some("new@example.com"), true),
        Tricks::default(),
    )
    .await;
    assert!(again.cookie("session").is_none());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_person_links_and_unlinks_a_provider_from_their_account(db: PgPool) {
    let mock = Mock::start().await;
    let site = Client::site(&db, true).await;
    provider(&db, &mock).await;
    person(&db, "ada", "ada@work.example").await;
    let ada = site.log_in("ada").await;
    let page = ada.get("/user/account").await.props();
    assert_eq!(
        page["providers"],
        json!([{ "id": "work", "label": "Work account", "linked": false }])
    );

    let reply = through_provider(
        &ada,
        &mock,
        "/user/account/sso/work",
        identity("sub-ada", Some("someone@elsewhere.example"), true),
        Tricks::default(),
    )
    .await;
    assert_eq!(reply.location.as_deref(), Some("/user/account"));
    let page = ada.get("/user/account").await.props();
    assert_eq!(page["providers"][0]["linked"], true);

    // Now the provider logs them in, from a browser with no session.
    let login = through_provider(
        &site,
        &mock,
        "/user/sso/work",
        identity("sub-ada", None, false),
        Tricks::default(),
    )
    .await;
    assert!(login.cookie("session").is_some());

    let unlinked = ada.post("/user/account/sso/work/unlink", json!({})).await;
    assert_eq!(unlinked.status, StatusCode::SEE_OTHER);
    assert_eq!(
        ada.get("/user/account").await.props()["providers"][0]["linked"],
        false
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn linking_needs_a_login_and_cannot_be_finished_in_another_browser(db: PgPool) {
    let mock = Mock::start().await;
    let site = Client::site(&db, true).await;
    provider(&db, &mock).await;
    person(&db, "ada", "ada@work.example").await;
    assert_eq!(
        site.get("/user/account/sso/work").await.status,
        StatusCode::FORBIDDEN
    );

    let ada = site.log_in("ada").await;
    let started = ada.get("/user/account/sso/work").await;
    let cookie = started.cookie("sso_state").unwrap();
    let (code, state) = mock.sign_in(
        &started.location.unwrap(),
        identity("sub-ada", Some("ada@work.example"), true),
        Tricks::default(),
    );
    // Someone else's browser, with the state but not the login.
    let stranger = site.with_extra_cookie(&cookie);
    let reply = stranger
        .get(&format!(
            "/user/sso/work/callback?code={code}&state={state}"
        ))
        .await;
    assert!(reply.cookie("session").is_none());
    assert!(
        reply.props()["message"]
            .as_str()
            .unwrap()
            .starts_with("Sign-in did not work")
    );
    assert_eq!(
        sqlx::query_scalar!(r#"SELECT count(*) AS "n!" FROM user_identity"#)
            .fetch_one(&db)
            .await
            .unwrap(),
        0
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn only_administrators_of_users_manage_providers_and_the_secret_is_never_shown(db: PgPool) {
    let site = Client::site(&db, true).await;
    person(&db, "ada", "ada@example.com").await;
    let form = json!({
        "id": "work", "label": "Work account", "issuer": "https://id.example.com",
        "clientId": "abc", "clientSecret": "very-secret-value", "enabled": true,
    });
    let ada = site.log_in("ada").await;
    assert_eq!(
        ada.get("/admin/people/sso").await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        ada.post("/admin/people/sso", form.clone()).await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        site.post("/admin/people/sso", form.clone()).await.status,
        StatusCode::FORBIDDEN
    );

    let admin = site.log_in("admin").await;
    let saved = admin.post("/admin/people/sso", form.clone()).await;
    assert_eq!(saved.status, StatusCode::SEE_OTHER, "{}", saved.body);
    let page = admin.get("/admin/people/sso").await;
    assert!(!page.body.contains("very-secret-value"));
    assert_eq!(page.props()["providers"][0]["hasSecret"], true);
    assert_eq!(
        page.props()["providers"][0]["callback"],
        "http://localhost/user/sso/work/callback"
    );

    let mut bad = form.clone();
    bad["issuer"] = Value::from("http://id.example.com");
    let refused = admin.post("/admin/people/sso", bad).await;
    assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);

    assert_eq!(
        ada.post("/admin/people/sso/work/delete", json!({}))
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        admin
            .post("/admin/people/sso/work/delete", json!({}))
            .await
            .status,
        StatusCode::SEE_OTHER
    );
    assert_eq!(
        admin.get("/admin/people/sso").await.props()["providers"],
        json!([])
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn providers_cannot_be_added_without_a_secret_key(db: PgPool) {
    let site = Client::site(&db, false).await;
    let admin = site.log_in("admin").await;
    let form = json!({
        "id": "work", "label": "Work", "issuer": "https://id.example.com",
        "clientId": "abc", "clientSecret": "s", "enabled": true,
    });
    assert_eq!(
        admin.post("/admin/people/sso", form).await.status,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(
        admin.get("/admin/people/sso").await.props()["secretKeySet"],
        false
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn providers_do_not_link_by_email_unless_the_form_says_so(db: PgPool) {
    let site = Client::site(&db, true).await;
    let admin = site.log_in("admin").await;
    let mut form = json!({
        "id": "work", "label": "Work account", "issuer": "https://id.example.com",
        "clientId": "abc", "clientSecret": "s", "enabled": true,
    });
    assert_eq!(
        admin.post("/admin/people/sso", form.clone()).await.status,
        StatusCode::SEE_OTHER
    );
    let page = admin.get("/admin/people/sso").await;
    assert_eq!(page.props()["providers"][0]["linkByEmail"], false);
    form["linkByEmail"] = Value::from(true);
    admin.post("/admin/people/sso", form).await;
    let page = admin.get("/admin/people/sso").await;
    assert_eq!(page.props()["providers"][0]["linkByEmail"], true);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn too_many_open_sign_ins_from_one_network_get_a_calm_page(db: PgPool) {
    let mock = Mock::start().await;
    let site = Client::site(&db, true).await;
    provider(&db, &mock).await;
    for _ in 0..20 {
        assert_eq!(
            site.get("/user/sso/work").await.status,
            StatusCode::SEE_OTHER
        );
    }
    let refused = site.get("/user/sso/work").await;
    assert_eq!(refused.status, StatusCode::OK);
    assert!(refused.body.contains("Too many sign-in attempts"));
    assert!(refused.body.contains("Try again in a few minutes."));
}
