#![allow(clippy::unwrap_used)]

use std::net::{IpAddr, Ipv4Addr};

mod common {
    pub mod mock_oidc;
}

use common::mock_oidc::{CLIENT_ID, CLIENT_SECRET, Identity, Mock, Tricks};
use rustpal_auth::{
    Error, NewUser, User, UserId,
    oidc::{self, Answer, NewAccounts, Provider, ProviderSettings, SignedIn},
};
use rustpal_core::SecretKey;
use sqlx::PgPool;

const KEY: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const REDIRECT: &str = "https://site.example/user/sso/work/callback";
const PASSWORD: &str = "correct horse";

fn key() -> SecretKey {
    SecretKey::parse(KEY).unwrap()
}

fn ada(verified: bool) -> Identity {
    Identity {
        subject: "subject-ada",
        email: Some("ada@example.com"),
        email_verified: verified,
        name: Some("ada"),
    }
}

const HOME: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1));

async fn provider(db: &PgPool, mock: &Mock) {
    provider_linking(db, mock, true).await;
}

async fn provider_linking(db: &PgPool, mock: &Mock, link_by_email: bool) {
    let settings = ProviderSettings {
        id: "work",
        label: "Work account",
        issuer: &mock.issuer,
        client_id: CLIENT_ID,
        client_secret: Some(CLIENT_SECRET),
        enabled: true,
        link_by_email,
    };
    Provider::save(db, &key(), &settings).await.unwrap();
}

async fn person(db: &PgPool, name: &str, email: Option<&str>) -> UserId {
    let user = NewUser {
        name,
        email,
        password: PASSWORD,
        roles: &[],
        active: true,
        unverified: false,
    };
    User::create_with(db, user).await.unwrap()
}

/// A complete sign-in. The browser keeps the state it was given.
async fn sign_in(
    db: &PgPool,
    mock: &Mock,
    identity: Identity,
    accounts: NewAccounts,
    link: Option<UserId>,
    tricks: Tricks,
) -> Result<SignedIn, Error> {
    let start = oidc::begin(db, &key(), "work", REDIRECT, link, HOME)
        .await
        .unwrap();
    let (code, state) = mock.sign_in(&start.url, identity, tricks);
    let answer = Answer {
        code: &code,
        state: &state,
        cookie_state: &start.state,
    };
    oidc::finish(db, &key(), "work", REDIRECT, &answer, link, accounts).await
}

async fn plain(
    db: &PgPool,
    mock: &Mock,
    identity: Identity,
    accounts: NewAccounts,
) -> Result<SignedIn, Error> {
    sign_in(db, mock, identity, accounts, None, Tricks::default()).await
}

async fn count(db: &PgPool, table: &str) -> i64 {
    match table {
        "users" => sqlx::query_scalar!(r#"SELECT count(*) AS "n!" FROM users"#),
        _ => sqlx::query_scalar!(r#"SELECT count(*) AS "n!" FROM user_identity"#),
    }
    .fetch_one(db)
    .await
    .unwrap()
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_verified_email_links_to_the_account_that_has_it(db: PgPool) {
    let mock = Mock::start().await;
    provider(&db, &mock).await;
    let id = person(&db, "ada", Some("Ada@Example.com")).await;
    let result = plain(&db, &mock, ada(true), NewAccounts::Closed)
        .await
        .unwrap();
    assert_eq!(result, SignedIn::User(id));
    assert_eq!(count(&db, "users").await, 1);

    // The identity is what counts from now on, not the address.
    let changed = Identity {
        email: Some("other@example.com"),
        ..ada(true)
    };
    let again = plain(&db, &mock, changed, NewAccounts::Closed)
        .await
        .unwrap();
    assert_eq!(again, SignedIn::User(id));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn an_unverified_email_creates_and_links_nothing(db: PgPool) {
    let mock = Mock::start().await;
    provider(&db, &mock).await;
    person(&db, "ada", Some("ada@example.com")).await;
    let result = plain(&db, &mock, ada(false), NewAccounts::Open).await;
    assert!(matches!(result, Err(Error::SignIn(_))));
    assert_eq!(count(&db, "users").await, 1);
    assert_eq!(count(&db, "identity").await, 0);

    let nobody = Identity {
        email: None,
        ..ada(true)
    };
    assert!(matches!(
        plain(&db, &mock, nobody, NewAccounts::Open).await,
        Err(Error::SignIn(_))
    ));
    assert_eq!(count(&db, "users").await, 1);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn blocked_and_unconfirmed_accounts_are_not_linked_by_email(db: PgPool) {
    let mock = Mock::start().await;
    provider(&db, &mock).await;
    let id = person(&db, "ada", Some("ada@example.com")).await;
    User::set_active(&db, id, false).await.unwrap();
    assert!(matches!(
        plain(&db, &mock, ada(true), NewAccounts::Open).await,
        Err(Error::SignIn(_))
    ));
    assert_eq!(count(&db, "identity").await, 0);

    sqlx::query!(
        "UPDATE users SET active = true, signup = 'unverified' WHERE id = $1",
        id.0
    )
    .execute(&db)
    .await
    .unwrap();
    assert!(matches!(
        plain(&db, &mock, ada(true), NewAccounts::Open).await,
        Err(Error::SignIn(_))
    ));
    assert_eq!(count(&db, "identity").await, 0);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_linked_account_that_was_blocked_cannot_sign_in(db: PgPool) {
    let mock = Mock::start().await;
    provider(&db, &mock).await;
    let id = person(&db, "ada", Some("ada@example.com")).await;
    plain(&db, &mock, ada(true), NewAccounts::Closed)
        .await
        .unwrap();
    User::set_active(&db, id, false).await.unwrap();
    assert!(matches!(
        plain(&db, &mock, ada(true), NewAccounts::Closed).await,
        Err(Error::SignIn(_))
    ));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn new_accounts_follow_the_registration_setting(db: PgPool) {
    let mock = Mock::start().await;
    provider(&db, &mock).await;
    let closed = plain(&db, &mock, ada(true), NewAccounts::Closed).await;
    assert!(matches!(closed, Err(Error::SignIn(_))));
    assert_eq!(count(&db, "users").await, 0);

    let SignedIn::User(id) = plain(&db, &mock, ada(true), NewAccounts::Open)
        .await
        .unwrap()
    else {
        panic!("expected an account");
    };
    let session = User::start_session(&db, id, true).await.unwrap();
    assert_eq!(
        User::from_session(&db, &session)
            .await
            .unwrap()
            .unwrap()
            .name,
        "ada"
    );
    assert!(User::is_sso_session(&db, &session).await.unwrap());
    // Nobody knows its password, so only the provider gets in.
    assert_eq!(
        User::log_in(&db, "ada", "", "192.0.2.1".parse().unwrap())
            .await
            .unwrap(),
        None
    );

    // The same name is taken, so another one is used.
    let second = Identity {
        subject: "subject-other",
        email: Some("other@example.com"),
        ..ada(true)
    };
    let SignedIn::User(other) = plain(&db, &mock, second, NewAccounts::Open).await.unwrap() else {
        panic!("expected an account");
    };
    assert_ne!(other, id);
    assert_eq!(count(&db, "users").await, 2);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn accounts_that_need_approval_wait_for_it(db: PgPool) {
    let mock = Mock::start().await;
    provider(&db, &mock).await;
    let result = plain(&db, &mock, ada(true), NewAccounts::NeedsApproval)
        .await
        .unwrap();
    assert_eq!(result, SignedIn::AwaitingApproval);
    let users = User::list(&db).await.unwrap();
    assert_eq!(users.len(), 1);
    assert!(users[0].awaiting_approval && !users[0].active);
    // Until then it cannot sign in either.
    assert!(matches!(
        plain(&db, &mock, ada(true), NewAccounts::NeedsApproval).await,
        Err(Error::SignIn(_))
    ));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_state_that_does_not_match_the_browser_is_refused(db: PgPool) {
    let mock = Mock::start().await;
    provider(&db, &mock).await;
    let start = oidc::begin(&db, &key(), "work", REDIRECT, None, HOME)
        .await
        .unwrap();
    let (code, state) = mock.sign_in(&start.url, ada(true), Tricks::default());
    for cookie_state in ["", "something else"] {
        let answer = Answer {
            code: &code,
            state: &state,
            cookie_state,
        };
        let result = oidc::finish(
            &db,
            &key(),
            "work",
            REDIRECT,
            &answer,
            None,
            NewAccounts::Open,
        )
        .await;
        assert!(matches!(result, Err(Error::SignIn(_))));
    }
    // A state that was never given out.
    let answer = Answer {
        code: &code,
        state: "invented",
        cookie_state: "invented",
    };
    let result = oidc::finish(
        &db,
        &key(),
        "work",
        REDIRECT,
        &answer,
        None,
        NewAccounts::Open,
    )
    .await;
    assert!(matches!(result, Err(Error::SignIn(_))));
    assert_eq!(count(&db, "users").await, 0);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn an_answer_can_be_used_once(db: PgPool) {
    let mock = Mock::start().await;
    provider(&db, &mock).await;
    let start = oidc::begin(&db, &key(), "work", REDIRECT, None, HOME)
        .await
        .unwrap();
    let (code, state) = mock.sign_in(&start.url, ada(true), Tricks::default());
    let answer = Answer {
        code: &code,
        state: &state,
        cookie_state: &start.state,
    };
    let first = oidc::finish(
        &db,
        &key(),
        "work",
        REDIRECT,
        &answer,
        None,
        NewAccounts::Open,
    )
    .await;
    assert!(first.is_ok());
    let second = oidc::finish(
        &db,
        &key(),
        "work",
        REDIRECT,
        &answer,
        None,
        NewAccounts::Open,
    )
    .await;
    assert!(matches!(second, Err(Error::SignIn(_))));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn an_id_token_with_another_nonce_or_audience_is_refused(db: PgPool) {
    let mock = Mock::start().await;
    provider(&db, &mock).await;
    let wrong_nonce = Tricks {
        nonce: Some("not the one that was sent".into()),
        ..Tricks::default()
    };
    let result = sign_in(&db, &mock, ada(true), NewAccounts::Open, None, wrong_nonce).await;
    assert!(matches!(result, Err(Error::SignIn(_))));
    let wrong_audience = Tricks {
        audience: Some("another-client".into()),
        ..Tricks::default()
    };
    let result = sign_in(
        &db,
        &mock,
        ada(true),
        NewAccounts::Open,
        None,
        wrong_audience,
    )
    .await;
    assert!(matches!(result, Err(Error::SignIn(_))));
    assert_eq!(count(&db, "users").await, 0);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn people_link_a_provider_to_their_own_account_themselves(db: PgPool) {
    let mock = Mock::start().await;
    provider(&db, &mock).await;
    let ada_id = person(&db, "ada", Some("ada@example.com")).await;
    let grace = person(&db, "grace", Some("grace@example.com")).await;

    // The provider's email is not the account's, and that does not matter.
    let theirs = Identity {
        subject: "subject-1",
        email: Some("someone@elsewhere.example"),
        email_verified: true,
        name: None,
    };
    let linked = sign_in(
        &db,
        &mock,
        theirs.clone(),
        NewAccounts::Closed,
        Some(ada_id),
        Tricks::default(),
    )
    .await
    .unwrap();
    assert_eq!(linked, SignedIn::Linked(ada_id));
    assert_eq!(
        oidc::identities(&db, ada_id).await.unwrap(),
        [("work".to_owned(), "Work account".to_owned())]
    );
    assert_eq!(
        plain(&db, &mock, theirs.clone(), NewAccounts::Closed)
            .await
            .unwrap(),
        SignedIn::User(ada_id)
    );

    // Grace cannot take that identity over, and cannot link a second one.
    let taken = sign_in(
        &db,
        &mock,
        theirs,
        NewAccounts::Closed,
        Some(grace),
        Tricks::default(),
    )
    .await;
    assert!(matches!(taken, Err(Error::SignIn(_))));
    let another = Identity {
        subject: "subject-2",
        ..ada(true)
    };
    let second = sign_in(
        &db,
        &mock,
        another,
        NewAccounts::Closed,
        Some(ada_id),
        Tricks::default(),
    )
    .await;
    assert!(matches!(second, Err(Error::SignIn(_))));

    oidc::unlink(&db, ada_id, "work").await.unwrap();
    assert!(oidc::identities(&db, ada_id).await.unwrap().is_empty());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn linking_must_be_finished_by_the_person_who_started_it(db: PgPool) {
    let mock = Mock::start().await;
    provider(&db, &mock).await;
    let ada_id = person(&db, "ada", None).await;
    let grace = person(&db, "grace", None).await;
    let start = oidc::begin(&db, &key(), "work", REDIRECT, Some(ada_id), HOME)
        .await
        .unwrap();
    let (code, state) = mock.sign_in(&start.url, ada(true), Tricks::default());
    let answer = Answer {
        code: &code,
        state: &state,
        cookie_state: &start.state,
    };
    for current in [None, Some(grace)] {
        let start = oidc::begin(&db, &key(), "work", REDIRECT, Some(ada_id), HOME)
            .await
            .unwrap();
        let (code, state) = mock.sign_in(&start.url, ada(true), Tricks::default());
        let answer = Answer {
            code: &code,
            state: &state,
            cookie_state: &start.state,
        };
        let result = oidc::finish(
            &db,
            &key(),
            "work",
            REDIRECT,
            &answer,
            current,
            NewAccounts::Open,
        )
        .await;
        assert!(matches!(result, Err(Error::SignIn(_))));
    }
    let _ = answer;
    assert_eq!(count(&db, "identity").await, 0);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn every_failure_looks_the_same_to_the_person(db: PgPool) {
    let mock = Mock::start().await;
    provider(&db, &mock).await;
    let blocked = person(&db, "ada", Some("ada@example.com")).await;
    User::set_active(&db, blocked, false).await.unwrap();
    let messages = [
        plain(&db, &mock, ada(true), NewAccounts::Open).await, // blocked account
        plain(&db, &mock, ada(false), NewAccounts::Open).await, // unverified
        plain(
            &db,
            &mock,
            Identity {
                subject: "new",
                email: Some("new@example.com"),
                email_verified: true,
                name: None,
            },
            NewAccounts::Closed,
        )
        .await, // registration closed
    ]
    .map(|result| result.unwrap_err().to_string());
    assert!(messages.iter().all(|message| *message == messages[0]));
    assert!(!messages[0].contains("ada"));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn the_client_secret_is_sealed_and_never_listed(db: PgPool) {
    let mock = Mock::start().await;
    provider(&db, &mock).await;
    let stored = sqlx::query_scalar!("SELECT client_secret FROM oidc_provider WHERE id = 'work'")
        .fetch_one(&db)
        .await
        .unwrap()
        .unwrap();
    assert!(!String::from_utf8_lossy(&stored).contains(CLIENT_SECRET));
    assert!(Provider::list(&db).await.unwrap()[0].has_secret);

    // Saving without a secret keeps the one that is there.
    let settings = ProviderSettings {
        id: "work",
        label: "Renamed",
        issuer: &mock.issuer,
        client_id: CLIENT_ID,
        client_secret: None,
        enabled: true,
        link_by_email: true,
    };
    Provider::save(&db, &key(), &settings).await.unwrap();
    let again = sqlx::query_scalar!("SELECT client_secret FROM oidc_provider WHERE id = 'work'")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(again.unwrap(), stored);
    plain(&db, &mock, ada(true), NewAccounts::Open)
        .await
        .unwrap();
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn the_state_is_stored_only_as_a_hash(db: PgPool) {
    let mock = Mock::start().await;
    provider(&db, &mock).await;
    let start = oidc::begin(&db, &key(), "work", REDIRECT, None, HOME)
        .await
        .unwrap();
    let stored = sqlx::query_scalar!("SELECT state_hash FROM oidc_login")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_ne!(stored, start.state.as_bytes());
    assert_eq!(stored.len(), 32);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn providers_that_are_off_or_unreachable_fail_like_everything_else(db: PgPool) {
    let mock = Mock::start().await;
    provider(&db, &mock).await;
    sqlx::query!("UPDATE oidc_provider SET enabled = false")
        .execute(&db)
        .await
        .unwrap();
    let result = oidc::begin(&db, &key(), "work", REDIRECT, None, HOME).await;
    assert!(matches!(result, Err(Error::SignIn(_))));
    assert!(matches!(
        oidc::begin(&db, &key(), "nothing", REDIRECT, None, HOME).await,
        Err(Error::SignIn(_))
    ));
    sqlx::query!("UPDATE oidc_provider SET enabled = true, issuer = 'http://127.0.0.1:1'")
        .execute(&db)
        .await
        .unwrap();
    assert!(matches!(
        oidc::begin(&db, &key(), "work", REDIRECT, None, HOME).await,
        Err(Error::SignIn(_))
    ));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn providers_are_checked_when_saved(db: PgPool) {
    let bad = |id: &'static str, issuer: &'static str, client_id: &'static str| ProviderSettings {
        id,
        label: "Work",
        issuer,
        client_id,
        client_secret: None,
        enabled: true,
        link_by_email: true,
    };
    for settings in [
        bad("Work Account", "https://id.example.com", "x"),
        bad("work", "http://id.example.com", "x"),
        bad("work", "https://id.example.com", " "),
        bad("", "https://id.example.com", "x"),
    ] {
        let result = Provider::save(&db, &key(), &settings).await;
        assert!(matches!(result, Err(Error::InvalidProvider(_))));
    }
    assert!(Provider::list(&db).await.unwrap().is_empty());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn deleting_a_user_removes_their_links_to_providers(db: PgPool) {
    let mock = Mock::start().await;
    provider(&db, &mock).await;
    let id = person(&db, "ada", Some("ada@example.com")).await;
    plain(&db, &mock, ada(true), NewAccounts::Closed)
        .await
        .unwrap();
    oidc::begin(&db, &key(), "work", REDIRECT, Some(id), HOME)
        .await
        .unwrap();
    assert_eq!(count(&db, "identity").await, 1);
    sqlx::query!("DELETE FROM users WHERE id = $1", id.0)
        .execute(&db)
        .await
        .unwrap();
    assert_eq!(count(&db, "identity").await, 0);
    let waiting = sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM oidc_login WHERE link_user_id IS NOT NULL"#
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(waiting, 0);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn many_sign_ins_can_start_from_one_address(db: PgPool) {
    let mock = Mock::start().await;
    provider(&db, &mock).await;
    for _ in 0..12 {
        oidc::begin(&db, &key(), "work", REDIRECT, None, HOME)
            .await
            .unwrap();
    }
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn an_account_with_two_factor_login_is_not_linked_by_email(db: PgPool) {
    let mock = Mock::start().await;
    provider(&db, &mock).await;
    let id = person(&db, "ada", Some("ada@example.com")).await;
    sqlx::query!(
        "INSERT INTO user_totp (user_id, secret, confirmed_at) VALUES ($1, '\\x00', now())",
        id.0
    )
    .execute(&db)
    .await
    .unwrap();
    let result = plain(&db, &mock, ada(true), NewAccounts::Open).await;
    assert!(matches!(result, Err(Error::SignIn(_))));
    assert_eq!(count(&db, "identity").await, 0);
    // The owner can still link it when logged in.
    let linked = sign_in(
        &db,
        &mock,
        ada(true),
        NewAccounts::Closed,
        Some(id),
        Tricks::default(),
    )
    .await
    .unwrap();
    assert_eq!(linked, SignedIn::Linked(id));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn an_account_with_roles_is_not_linked_by_email_when_someone_changed_its_address(db: PgPool) {
    let mock = Mock::start().await;
    provider(&db, &mock).await;
    let admin = person(&db, "boss", Some("boss@example.com")).await;
    sqlx::query(
        "INSERT INTO roles (id, label, is_admin) VALUES ('administrator', 'Administrator', true)",
    )
    .execute(&db)
    .await
    .unwrap();
    sqlx::query("INSERT INTO user_roles (user_id, role_id) VALUES ($1, 'administrator')")
        .bind(admin.0)
        .execute(&db)
        .await
        .unwrap();
    // A user administrator sets the address to one they control.
    User::set_email(&db, admin, Some("attacker@example.com"))
        .await
        .unwrap();
    let attacker = Identity {
        subject: "subject-attacker",
        email: Some("attacker@example.com"),
        email_verified: true,
        name: None,
    };
    let result = plain(&db, &mock, attacker, NewAccounts::Open).await;
    assert!(matches!(result, Err(Error::SignIn(_))));
    assert_eq!(count(&db, "identity").await, 0);
    assert_eq!(count(&db, "users").await, 1);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn changing_the_issuer_forgets_who_was_linked_through_the_old_one(db: PgPool) {
    let mock = Mock::start().await;
    provider(&db, &mock).await;
    let id = person(&db, "ada", Some("ada@example.com")).await;
    plain(&db, &mock, ada(true), NewAccounts::Closed)
        .await
        .unwrap();
    assert_eq!(count(&db, "identity").await, 1);

    // Saving again with the same issuer keeps them.
    provider(&db, &mock).await;
    assert_eq!(count(&db, "identity").await, 1);

    let other = Mock::start().await;
    provider(&db, &other).await;
    assert_eq!(count(&db, "identity").await, 0);
    assert!(oidc::identities(&db, id).await.unwrap().is_empty());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_provider_with_a_token_address_without_https_is_refused(db: PgPool) {
    let mock = Mock::start().await;
    provider(&db, &mock).await;
    mock.set_token_endpoint("http://tokens.example.com/token");
    let result = oidc::begin(&db, &key(), "work", REDIRECT, None, HOME).await;
    assert!(matches!(result, Err(Error::SignIn(_))));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn an_account_has_one_identity_at_a_provider_even_when_links_race(db: PgPool) {
    let mock = Mock::start().await;
    provider(&db, &mock).await;
    let id = person(&db, "ada", None).await;
    let insert = |subject: &'static str| {
        let db = db.clone();
        async move {
            sqlx::query!(
                "INSERT INTO user_identity (provider, subject, user_id) VALUES ('work', $1, $2)",
                subject,
                id.0
            )
            .execute(&db)
            .await
        }
    };
    assert!(insert("one").await.is_ok());
    assert!(insert("two").await.is_err());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_provider_that_may_not_link_by_email_never_links_an_existing_account(db: PgPool) {
    let mock = Mock::start().await;
    provider_linking(&db, &mock, false).await;
    person(&db, "ada", Some("ada@example.com")).await;
    // Whether or not registration is open, the person gets the failure.
    for accounts in [NewAccounts::Open, NewAccounts::Closed] {
        let result = plain(&db, &mock, ada(true), accounts).await;
        assert!(matches!(result, Err(Error::SignIn(_))));
    }
    assert_eq!(count(&db, "identity").await, 0);
    assert_eq!(count(&db, "users").await, 1);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_provider_that_may_not_link_by_email_still_makes_new_accounts_and_known_links_work(
    db: PgPool,
) {
    let mock = Mock::start().await;
    provider_linking(&db, &mock, false).await;
    let SignedIn::User(first) = plain(&db, &mock, ada(true), NewAccounts::Open)
        .await
        .unwrap()
    else {
        panic!("expected an account");
    };
    assert_eq!(count(&db, "users").await, 1);
    // Signing in again finds the identity, not the email.
    let SignedIn::User(again) = plain(&db, &mock, ada(true), NewAccounts::Closed)
        .await
        .unwrap()
    else {
        panic!("expected the same account");
    };
    assert_eq!(first, again);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn the_owner_can_link_explicitly_when_the_provider_may_not_link_by_email(db: PgPool) {
    let mock = Mock::start().await;
    provider_linking(&db, &mock, false).await;
    let id = person(&db, "ada", Some("ada@example.com")).await;
    let linked = sign_in(
        &db,
        &mock,
        ada(true),
        NewAccounts::Closed,
        Some(id),
        Tricks::default(),
    )
    .await
    .unwrap();
    assert_eq!(linked, SignedIn::Linked(id));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn new_providers_do_not_link_by_email_until_an_administrator_says_so(db: PgPool) {
    let mock = Mock::start().await;
    provider_linking(&db, &mock, false).await;
    let listed = Provider::list(&db).await.unwrap();
    assert!(!listed[0].link_by_email);
    provider_linking(&db, &mock, true).await;
    assert!(Provider::list(&db).await.unwrap()[0].link_by_email);
}

async fn open_sign_ins(db: &PgPool, from: IpAddr, count: usize) -> Vec<Result<(), Error>> {
    let mut results = Vec::new();
    for _ in 0..count {
        results.push(
            oidc::begin(db, &key(), "work", REDIRECT, None, from)
                .await
                .map(|_| ()),
        );
    }
    results
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn one_network_cannot_keep_more_than_twenty_sign_ins_open(db: PgPool) {
    let mock = Mock::start().await;
    provider(&db, &mock).await;
    let results = open_sign_ins(&db, HOME, 21).await;
    assert!(results[..20].iter().all(Result::is_ok));
    assert!(matches!(results[20], Err(Error::TooManyAttempts)));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn one_network_filling_its_share_does_not_block_another(db: PgPool) {
    let mock = Mock::start().await;
    provider(&db, &mock).await;
    open_sign_ins(&db, HOME, 25).await;
    let other = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 2));
    assert!(
        open_sign_ins(&db, other, 20)
            .await
            .iter()
            .all(Result::is_ok)
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn ipv6_addresses_in_one_64_share_the_limit(db: PgPool) {
    let mock = Mock::start().await;
    provider(&db, &mock).await;
    let first: IpAddr = "2001:db8:1:2::1".parse().unwrap();
    let same_64: IpAddr = "2001:db8:1:2:ffff::9".parse().unwrap();
    let another_64: IpAddr = "2001:db8:1:3::1".parse().unwrap();
    assert!(
        open_sign_ins(&db, first, 20)
            .await
            .iter()
            .all(Result::is_ok)
    );
    assert!(matches!(
        open_sign_ins(&db, same_64, 1).await[0],
        Err(Error::TooManyAttempts)
    ));
    assert!(open_sign_ins(&db, another_64, 1).await[0].is_ok());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn expired_sign_ins_do_not_count_toward_the_limit(db: PgPool) {
    let mock = Mock::start().await;
    provider(&db, &mock).await;
    open_sign_ins(&db, HOME, 20).await;
    assert!(matches!(
        open_sign_ins(&db, HOME, 1).await[0],
        Err(Error::TooManyAttempts)
    ));
    sqlx::query!("UPDATE oidc_login SET expires_at = now() - interval '1 minute'")
        .execute(&db)
        .await
        .unwrap();
    assert!(open_sign_ins(&db, HOME, 20).await.iter().all(Result::is_ok));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn starting_sign_ins_at_the_same_moment_cannot_pass_the_limit(db: PgPool) {
    let mock = Mock::start().await;
    provider(&db, &mock).await;
    let starts: Vec<_> = (0..30)
        .map(|_| {
            let db = db.clone();
            tokio::spawn(
                async move { oidc::begin(&db, &key(), "work", REDIRECT, None, HOME).await },
            )
        })
        .collect();
    let mut started = 0;
    for start in starts {
        if start.await.unwrap().is_ok() {
            started += 1;
        }
    }
    assert_eq!(started, 20);
}
