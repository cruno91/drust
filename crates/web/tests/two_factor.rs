#![allow(clippy::unwrap_used)]

use std::{net::SocketAddr, path::Path, sync::Arc};

use axum::{
    Router,
    body::{Body, to_bytes},
    extract::connect_info::MockConnectInfo,
    http::{Method, Request, StatusCode, header},
};
use object_store::memory::InMemory;
use rustpal_auth::{RoleId, User, UserId, totp};
use rustpal_core::SecretKey;
use rustpal_web::{App, Assets, setup};
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

const PASSWORD: &str = "correct horse";
const KEY: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

struct Reply {
    status: StatusCode,
    location: Option<String>,
    cookies: Vec<String>,
    body: String,
}

impl Reply {
    fn props(&self) -> Value {
        serde_json::from_str::<Value>(&self.body).unwrap()["props"].take()
    }

    /// The `name=value` part of a cookie that was set.
    fn cookie(&self, name: &str) -> Option<String> {
        self.cookies
            .iter()
            .find(|cookie| cookie.starts_with(&format!("{name}=")))
            .map(|cookie| cookie.split(';').next().unwrap().to_owned())
    }
}

#[derive(Clone)]
struct Client {
    router: Router,
    cookies: Vec<String>,
}

impl Client {
    /// A site with an administrator and no secret key, made once per test: later
    /// calls find the administrator there already.
    async fn site_for_setup(db: &PgPool) -> Self {
        let _ = setup(db, "admin", PASSWORD).await;
        Self::build(db, false)
    }

    async fn site(db: &PgPool, key: bool) -> Self {
        let _ = setup(db, "admin", PASSWORD).await;
        Self::build(db, key)
    }

    fn build(db: &PgPool, key: bool) -> Self {
        let mut app = App::new(
            db.clone(),
            Arc::new(InMemory::new()),
            Assets::default(),
            true,
        )
        .unwrap();
        if key {
            app = app.with_secret_key(SecretKey::parse(KEY).unwrap());
        }
        let peer = SocketAddr::from(([192, 0, 2, 1], 1000));
        let router = app
            .router(Path::new("none"))
            .unwrap()
            .layer(MockConnectInfo(peer));
        Self {
            router,
            cookies: vec![],
        }
    }

    fn with_cookie(&self, cookie: &str) -> Self {
        Self {
            router: self.router.clone(),
            cookies: vec![cookie.to_owned()],
        }
    }

    async fn send(&self, method: Method, url: &str, body: Option<Value>) -> Reply {
        let mut request = Request::builder()
            .method(method)
            .uri(url)
            .header("x-inertia", "true")
            .header("x-inertia-version", "")
            .header(header::CONTENT_TYPE, "application/json");
        if !self.cookies.is_empty() {
            request = request.header(header::COOKIE, self.cookies.join("; "));
        }
        let body = body.map_or_else(Body::empty, |body| Body::from(body.to_string()));
        let response = self
            .router
            .clone()
            .oneshot(request.body(body).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let location = response
            .headers()
            .get(header::LOCATION)
            .map(|value| value.to_str().unwrap().to_owned());
        let cookies = response
            .headers()
            .get_all(header::SET_COOKIE)
            .iter()
            .map(|value| value.to_str().unwrap().to_owned())
            .collect();
        let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        Reply {
            status,
            location,
            cookies,
            body: String::from_utf8_lossy(&bytes).into_owned(),
        }
    }

    async fn get(&self, url: &str) -> Reply {
        self.send(Method::GET, url, None).await
    }

    async fn post(&self, url: &str, body: Value) -> Reply {
        self.send(Method::POST, url, Some(body)).await
    }

    /// A client that has logged in, for people without two-factor login.
    async fn log_in(&self, name: &str) -> Self {
        let reply = self
            .post("/user/login", json!({ "name": name, "password": PASSWORD }))
            .await;
        assert_eq!(reply.status, StatusCode::SEE_OTHER);
        self.with_cookie(&reply.cookie("session").unwrap())
    }
}

fn now_code(secret: &[u8], offset: i64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    totp::code(
        secret,
        totp::step_at(now).checked_add_signed(offset).unwrap(),
    )
}

async fn secret_of(db: &PgPool, name: &str) -> Vec<u8> {
    let sealed = sqlx::query_scalar!(
        "SELECT secret FROM user_totp JOIN users ON users.id = user_id WHERE name = $1",
        name
    )
    .fetch_one(db)
    .await
    .unwrap();
    SecretKey::parse(KEY)
        .unwrap()
        .open("totp", &sealed)
        .unwrap()
}

async fn person(db: &PgPool, name: &str, roles: &[&str]) -> UserId {
    let roles: Vec<_> = roles.iter().map(|id| RoleId::new(*id).unwrap()).collect();
    User::create(db, name, PASSWORD, &roles).await.unwrap()
}

/// Sets up two-factor login through the pages. Returns the client that is
/// logged in, the recovery codes and the secret.
async fn enrol(site: &Client, db: &PgPool, name: &str) -> (Client, Vec<String>, Vec<u8>) {
    let client = site.log_in(name).await;
    assert_eq!(
        client
            .post("/user/account/two-factor/start", json!({}))
            .await
            .status,
        StatusCode::SEE_OTHER
    );
    let secret = secret_of(db, name).await;
    // The code of the previous step, so that the next one can still be used to
    // log in afterwards.
    let reply = client
        .post(
            "/user/account/two-factor/confirm",
            json!({ "code": now_code(&secret, -1) }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let codes = reply.props()["recoveryCodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|code| code.as_str().unwrap().to_owned())
        .collect();
    (client, codes, secret)
}

/// Makes a role through the administration pages. Everything else about the
/// site is as `setup` leaves it.
async fn add_role(db: &PgPool, id: &str, permissions: &[&str]) {
    let site = Client::site_for_setup(db).await;
    let admin = site.log_in("admin").await;
    admin
        .post("/admin/roles", json!({ "id": id, "label": id }))
        .await;
    for permission in permissions {
        let change = json!({ "role": id, "permission": permission, "granted": true });
        let reply = admin.post("/admin/permissions", change).await;
        assert_eq!(reply.status, StatusCode::SEE_OTHER, "{permission}");
    }
}

async fn require_two_factor(db: &PgPool, roles: Value) {
    sqlx::query!(
        "UPDATE config SET data = jsonb_set(data, '{two_factor_roles}', $1) WHERE name = 'accounts'",
        roles
    )
    .execute(db)
    .await
    .unwrap();
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn people_without_two_factor_log_in_with_the_password_alone(db: PgPool) {
    let site = Client::site(&db, true).await;
    person(&db, "ada", &[]).await;
    let ada = site.log_in("ada").await;
    assert_eq!(ada.get("/user/account").await.status, StatusCode::OK);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_password_alone_starts_no_session_when_two_factor_is_on(db: PgPool) {
    let site = Client::site(&db, true).await;
    person(&db, "ada", &[]).await;
    enrol(&site, &db, "ada").await;

    let reply = site
        .post(
            "/user/login",
            json!({ "name": "ada", "password": PASSWORD }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER);
    assert_eq!(reply.location.as_deref(), Some("/user/login/code"));
    assert!(reply.cookie("session").is_none());
    let challenge = reply.cookie("login_challenge").unwrap();
    assert!(
        reply
            .cookies
            .iter()
            .all(|cookie| cookie.contains("HttpOnly"))
    );

    // The challenge is not a login.
    let waiting = site.with_cookie(&challenge);
    assert_eq!(
        waiting.get("/user/account").await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(waiting.get("/user/login/code").await.status, StatusCode::OK);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_right_code_logs_in_once_and_a_wrong_one_does_not(db: PgPool) {
    let site = Client::site(&db, true).await;
    person(&db, "ada", &[]).await;
    let (_, _, secret) = enrol(&site, &db, "ada").await;
    let login = async || {
        let reply = site
            .post(
                "/user/login",
                json!({ "name": "ada", "password": PASSWORD }),
            )
            .await;
        site.with_cookie(&reply.cookie("login_challenge").unwrap())
    };

    let waiting = login().await;
    let wrong = waiting
        .post("/user/login/code", json!({ "code": "abcdef" }))
        .await;
    assert_eq!(wrong.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(wrong.props()["errors"]["code"], "The code is incorrect.");
    assert!(wrong.cookie("session").is_none());

    let right = waiting
        .post("/user/login/code", json!({ "code": now_code(&secret, 0) }))
        .await;
    assert_eq!(right.status, StatusCode::SEE_OTHER);
    let session = right.cookie("session").unwrap();
    let ada = site.with_cookie(&session);
    assert_eq!(ada.get("/user/account").await.status, StatusCode::OK);

    // The same code does not log in again, and the challenge is used up.
    let again = login().await;
    let reused = again
        .post("/user/login/code", json!({ "code": now_code(&secret, 0) }))
        .await;
    assert_eq!(reused.status, StatusCode::UNPROCESSABLE_ENTITY);
    let used = waiting
        .post("/user/login/code", json!({ "code": now_code(&secret, 1) }))
        .await;
    assert_eq!(used.status, StatusCode::SEE_OTHER);
    assert_eq!(used.location.as_deref(), Some("/user/login"));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_recovery_code_logs_in_once(db: PgPool) {
    let site = Client::site(&db, true).await;
    person(&db, "ada", &[]).await;
    let (_, codes, _) = enrol(&site, &db, "ada").await;
    for (index, expected) in [
        (0, StatusCode::SEE_OTHER),
        (1, StatusCode::UNPROCESSABLE_ENTITY),
    ] {
        let reply = site
            .post(
                "/user/login",
                json!({ "name": "ada", "password": PASSWORD }),
            )
            .await;
        let waiting = site.with_cookie(&reply.cookie("login_challenge").unwrap());
        let reply = waiting
            .post("/user/login/code", json!({ "code": codes[0] }))
            .await;
        assert_eq!(reply.status, expected);
        assert_eq!(reply.cookie("session").is_some(), index == 0);
    }
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn guessing_codes_is_stopped(db: PgPool) {
    let site = Client::site(&db, true).await;
    person(&db, "ada", &[]).await;
    enrol(&site, &db, "ada").await;
    let mut statuses = vec![];
    for _ in 0..8 {
        let reply = site
            .post(
                "/user/login",
                json!({ "name": "ada", "password": PASSWORD }),
            )
            .await;
        let Some(challenge) = reply.cookie("login_challenge") else {
            statuses.push(reply.status);
            continue;
        };
        let reply = site
            .with_cookie(&challenge)
            .post("/user/login/code", json!({ "code": "123456" }))
            .await;
        statuses.push(reply.status);
        assert!(reply.cookie("session").is_none());
    }
    // Entering codes is limited like entering passwords.
    let reply = site
        .post(
            "/user/login",
            json!({ "name": "ada", "password": PASSWORD }),
        )
        .await;
    let waiting = site.with_cookie(&reply.cookie("login_challenge").unwrap());
    let blocked = waiting
        .post("/user/login/code", json!({ "code": "123456" }))
        .await;
    assert_eq!(
        blocked.props()["errors"]["code"],
        "Too many attempts. Try again in a while."
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn after_five_wrong_codes_the_right_one_does_not_log_in(db: PgPool) {
    let site = Client::site(&db, true).await;
    person(&db, "ada", &[]).await;
    let (_, _, secret) = enrol(&site, &db, "ada").await;
    let reply = site
        .post(
            "/user/login",
            json!({ "name": "ada", "password": PASSWORD }),
        )
        .await;
    let waiting = site.with_cookie(&reply.cookie("login_challenge").unwrap());
    for _ in 0..5 {
        waiting
            .post("/user/login/code", json!({ "code": "123456" }))
            .await;
    }
    let late = waiting
        .post("/user/login/code", json!({ "code": now_code(&secret, 0) }))
        .await;
    // Either the challenge has ended or the limit on codes applies.
    assert!(late.cookie("session").is_none());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn the_code_page_needs_a_challenge(db: PgPool) {
    let site = Client::site(&db, true).await;
    let reply = site.get("/user/login/code").await;
    assert_eq!(reply.location.as_deref(), Some("/user/login"));
    let reply = site
        .with_cookie("login_challenge=nothing")
        .post("/user/login/code", json!({ "code": "123456" }))
        .await;
    assert_eq!(reply.location.as_deref(), Some("/user/login"));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_role_that_must_use_two_factor_is_sent_to_set_it_up(db: PgPool) {
    add_role(&db, "editor", &["access content"]).await;
    let site = Client::site(&db, true).await;
    person(&db, "ada", &["editor"]).await;
    person(&db, "grace", &[]).await;
    require_two_factor(&db, json!(["editor"])).await;

    let ada = site.log_in("ada").await;
    let page = ada.get("/node/add").await;
    assert_eq!(page.status, StatusCode::SEE_OTHER);
    assert_eq!(page.location.as_deref(), Some("/user/account/two-factor"));
    assert_eq!(ada.get("/user/account").await.status, StatusCode::SEE_OTHER);
    // Changes are refused, not only pages.
    let change = ada
        .post(
            "/user/account/password",
            json!({ "current": PASSWORD, "new": "another one" }),
        )
        .await;
    assert_eq!(change.status, StatusCode::FORBIDDEN);
    // The setup itself and logging out stay open.
    let setup = ada.get("/user/account/two-factor").await;
    assert_eq!(setup.status, StatusCode::OK);
    assert_eq!(setup.props()["required"], true);
    assert_eq!(
        ada.post("/user/logout", json!({})).await.status,
        StatusCode::SEE_OTHER
    );
    // Other people are not asked.
    let grace = site.log_in("grace").await;
    assert_eq!(grace.get("/user/account").await.status, StatusCode::OK);

    // Once it is set up, the rest opens.
    let (ada, _, _) = enrol(&site, &db, "ada").await;
    assert_eq!(ada.get("/user/account").await.status, StatusCode::OK);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_role_that_must_use_two_factor_cannot_turn_it_off(db: PgPool) {
    add_role(&db, "editor", &["access content"]).await;
    let site = Client::site(&db, true).await;
    person(&db, "ada", &["editor"]).await;
    person(&db, "grace", &[]).await;
    require_two_factor(&db, json!(["editor"])).await;
    let (ada, ada_codes, _) = enrol(&site, &db, "ada").await;
    let refused = ada
        .post(
            "/user/account/two-factor/disable",
            json!({ "password": PASSWORD, "code": ada_codes[0] }),
        )
        .await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);

    // Someone who does not have to can, with the password and a code.
    let (grace, codes, _) = enrol(&site, &db, "grace").await;
    let wrong = grace
        .post(
            "/user/account/two-factor/disable",
            json!({ "password": "wrong password", "code": codes[0] }),
        )
        .await;
    assert_eq!(wrong.status, StatusCode::UNPROCESSABLE_ENTITY);
    let done = grace
        .post(
            "/user/account/two-factor/disable",
            json!({ "password": PASSWORD, "code": codes[0] }),
        )
        .await;
    assert_eq!(done.status, StatusCode::SEE_OTHER);
    assert_eq!(
        grace.get("/user/account/two-factor").await.props()["enrolled"],
        false
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn setting_up_is_refused_without_a_secret_key(db: PgPool) {
    let site = Client::site(&db, false).await;
    person(&db, "ada", &[]).await;
    let ada = site.log_in("ada").await;
    let page = ada.get("/user/account/two-factor").await;
    assert_eq!(page.props()["available"], false);
    let start = ada.post("/user/account/two-factor/start", json!({})).await;
    assert!(start.status.is_client_error());
    let stored = sqlx::query_scalar!(r#"SELECT count(*) AS "count!" FROM user_totp"#)
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(stored, 0);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn recovery_codes_are_shown_once(db: PgPool) {
    let site = Client::site(&db, true).await;
    person(&db, "ada", &[]).await;
    let (ada, codes, _) = enrol(&site, &db, "ada").await;
    assert_eq!(codes.len(), 10);
    let page = ada.get("/user/account/two-factor").await.props();
    assert_eq!(page["recoveryCodes"], Value::Null);
    assert_eq!(page["recoveryLeft"], 10);
    assert!(!page.to_string().contains(&codes[0]));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn administrators_can_remove_two_factor_login_and_others_cannot(db: PgPool) {
    add_role(&db, "helper", &["access content", "administer users"]).await;
    add_role(&db, "editor", &["access content"]).await;
    let site = Client::site(&db, true).await;
    let ada = person(&db, "ada", &[]).await;
    person(&db, "helen", &["helper"]).await;
    person(&db, "eve", &["editor"]).await;
    enrol(&site, &db, "ada").await;

    let path = format!("/admin/people/{}/two-factor/reset", ada.0);
    let eve = site.log_in("eve").await;
    assert_eq!(
        eve.post(&path, json!({})).await.status,
        StatusCode::FORBIDDEN
    );
    assert!(User::has_two_factor(&db, ada).await.unwrap());
    assert_eq!(
        site.post(&path, json!({})).await.status,
        StatusCode::FORBIDDEN
    );

    let helen = site.log_in("helen").await;
    let people = helen.get("/admin/people").await.props();
    let listed = people["users"].as_array().unwrap();
    assert!(
        listed
            .iter()
            .any(|user| user["name"] == "ada" && user["twoFactor"] == true)
    );
    assert_eq!(
        helen.post(&path, json!({})).await.status,
        StatusCode::SEE_OTHER
    );
    assert!(!User::has_two_factor(&db, ada).await.unwrap());
    // They log in with the password alone again.
    site.log_in("ada").await;
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn requiring_two_factor_needs_a_secret_key_and_real_roles(db: PgPool) {
    let without = Client::site(&db, false).await;
    let admin = without.log_in("admin").await;
    let settings = admin.get("/admin/people/settings").await.props()["settings"].clone();
    let save = |client: Client, roles: Value| {
        let original = settings.clone();
        async move {
            let mut changed = original.clone();
            changed["two_factor_roles"] = roles;
            client
                .post(
                    "/admin/people/settings",
                    json!({ "original": original, "changed": changed }),
                )
                .await
        }
    };
    let reply = save(admin.clone(), json!(["authenticated"])).await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        reply.props()["errors"]["two_factor_roles"]
            .as_str()
            .unwrap()
            .contains("SECRET_KEY")
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn requiring_two_factor_for_a_role_that_does_not_exist_is_refused(db: PgPool) {
    let site = Client::site(&db, true).await;
    let admin = site.log_in("admin").await;
    let settings = admin.get("/admin/people/settings").await.props()["settings"].clone();
    let mut changed = settings.clone();
    changed["two_factor_roles"] = json!(["ghost"]);
    let reply = admin
        .post(
            "/admin/people/settings",
            json!({ "original": settings, "changed": changed }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    let mut changed = settings.clone();
    changed["two_factor_roles"] = json!(["authenticated"]);
    let reply = admin
        .post(
            "/admin/people/settings",
            json!({ "original": settings, "changed": changed }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_password_reset_still_leads_to_the_code(db: PgPool) {
    let site = Client::site(&db, true).await;
    let id = person(&db, "ada", &[]).await;
    enrol(&site, &db, "ada").await;
    User::reset_password(&db, id, "a brand new password")
        .await
        .unwrap();
    let reply = site
        .post(
            "/user/login",
            json!({ "name": "ada", "password": "a brand new password" }),
        )
        .await;
    assert_eq!(reply.location.as_deref(), Some("/user/login/code"));
    assert!(reply.cookie("session").is_none());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn the_status_page_warns_when_there_is_no_secret_key(db: PgPool) {
    let site = Client::site(&db, false).await;
    let admin = site.log_in("admin").await;
    let checks = admin.get("/admin/reports/status").await.props()["checks"].to_string();
    assert!(checks.contains("SECRET_KEY is not set"), "{checks}");
}
