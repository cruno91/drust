#![allow(clippy::unwrap_used)]

use std::{
    net::SocketAddr,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

use axum::{
    Router,
    body::{Body, to_bytes},
    extract::connect_info::MockConnectInfo,
    http::{Method, Request, StatusCode, header},
};
use drust_auth::{NewUser, User};
use drust_mail::{Mailer, Outbox};
use drust_web::{App, Assets, Renderer, setup};
use object_store::memory::InMemory;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

const PASSWORD: &str = "correct horse";
const SITE_URL: &str = "https://site.example";

fn router(app: App) -> Router {
    let peer = SocketAddr::from(([192, 0, 2, 1], 1000));
    app.router(Path::new("none"))
        .unwrap()
        .layer(MockConnectInfo(peer))
}

struct Client {
    router: Router,
    cookie: Option<String>,
}

struct Reply {
    status: StatusCode,
    location: Option<String>,
    cookie: Option<String>,
    cache: Option<String>,
    body: String,
    bytes: Vec<u8>,
    headers: header::HeaderMap,
}

impl Reply {
    fn props(&self) -> Value {
        serde_json::from_str::<Value>(&self.body).unwrap()["props"].take()
    }
}

impl Client {
    async fn site(db: &PgPool) -> Self {
        setup(db, "admin", PASSWORD).await.unwrap();
        let app = App::new(
            db.clone(),
            Arc::new(InMemory::new()),
            Assets::default(),
            true,
        )
        .unwrap();
        Self {
            router: router(app),
            cookie: None,
        }
    }

    /// Like `site`, with email kept in memory and links built for `SITE_URL`.
    async fn site_with_mail(db: &PgPool) -> (Self, Outbox) {
        setup(db, "admin", PASSWORD).await.unwrap();
        let (mailer, outbox) = Mailer::memory();
        let app = App::new(
            db.clone(),
            Arc::new(InMemory::new()),
            Assets::default(),
            true,
        )
        .unwrap()
        .with_mail(mailer, SITE_URL);
        // Email is sent by background jobs, which the real server runs every
        // couple of seconds. Tests cannot wait that long.
        let mut system = drust_system::System::new(db.clone());
        for handler in app.modules().job_handlers() {
            system.register_job(handler).unwrap();
        }
        tokio::spawn(async move {
            loop {
                if system.tick().await.is_err() {
                    return;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        });
        let client = Self {
            router: router(app),
            cookie: None,
        };
        (client, outbox)
    }

    async fn log_in(&self, name: &str) -> Self {
        let reply = self
            .post("/user/login", json!({ "name": name, "password": PASSWORD }))
            .await;
        assert_eq!(reply.status, StatusCode::SEE_OTHER);
        let cookie = reply.cookie.unwrap();
        assert!(cookie.contains("HttpOnly") && cookie.contains("Secure"));
        let cookie = cookie.split(';').next().unwrap().to_owned();
        Self {
            router: self.router.clone(),
            cookie: Some(cookie),
        }
    }

    async fn send(&self, mut request: Request<Body>) -> Reply {
        if let Some(cookie) = &self.cookie {
            request
                .headers_mut()
                .insert(header::COOKIE, cookie.parse().unwrap());
        }
        let response = self.router.clone().oneshot(request).await.unwrap();
        let text = |name| {
            response
                .headers()
                .get(name)
                .map(|value| value.to_str().unwrap().to_owned())
        };
        let status = response.status();
        let headers = response.headers().clone();
        let (location, cookie) = (text(header::LOCATION), text(header::SET_COOKIE));
        let cache = text(header::CACHE_CONTROL);
        let bytes = to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap()
            .to_vec();
        Reply {
            status,
            location,
            cookie,
            cache,
            // Files are not text.
            body: String::from_utf8_lossy(&bytes).into_owned(),
            bytes,
            headers,
        }
    }

    async fn get(&self, url: &str) -> Reply {
        let request = Request::get(url)
            .header("x-inertia", "true")
            .header("x-inertia-version", "");
        self.send(request.body(Body::empty()).unwrap()).await
    }

    /// Like a browser form that is sent from the page, and not by Inertia.
    async fn post_form(&self, url: &str, fields: &[(&str, &str)]) -> Reply {
        let encoded: Vec<_> = fields
            .iter()
            .map(|(name, value)| {
                let value: String = value.bytes().map(|byte| format!("%{byte:02X}")).collect();
                format!("{name}={value}")
            })
            .collect();
        let request = Request::builder()
            .method(Method::POST)
            .uri(url)
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
        self.send(request.body(Body::from(encoded.join("&"))).unwrap())
            .await
    }

    async fn post(&self, url: &str, body: Value) -> Reply {
        let request = Request::builder()
            .method(Method::POST)
            .uri(url)
            .header("x-inertia", "true")
            .header(header::CONTENT_TYPE, "application/json");
        self.send(request.body(Body::from(body.to_string())).unwrap())
            .await
    }
}

fn article(title: &str, revision: Option<i64>) -> Value {
    json!({
        "title": title,
        "state": "published",
        "alias": "/hello",
        "fields": { "body": [{ "type": "html", "value": "<p>Hi<script>alert(1)</script></p>" }] },
        "revision": revision,
    })
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn an_article_can_be_written_read_edited_and_deleted(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    assert_eq!(visitor.get("/").await.props()["nodes"], json!([]));

    let reply = admin
        .post("/node/add/article", article("First", None))
        .await;
    assert_eq!(reply.location.as_deref(), Some("/hello"));
    // Cached pages change as soon as the content does.
    assert_eq!(visitor.get("/").await.props()["nodes"][0]["title"], "First");
    let page = visitor.get("/hello").await.props();
    assert_eq!(page["node"]["title"], "First");
    assert_eq!(page["canEdit"], false);

    let id = &page["node"]["id"];
    let form = admin.get(&format!("/node/{id}/edit")).await.props();
    let revision = form["node"]["revision"].as_i64();
    let edit = format!("/node/{id}/edit");
    assert_eq!(
        admin.post(&edit, article("Second", revision)).await.status,
        StatusCode::SEE_OTHER
    );
    assert_eq!(
        visitor.get("/hello").await.props()["node"]["title"],
        "Second"
    );
    let stale = admin.post(&edit, article("Third", revision)).await;
    assert_eq!(stale.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(stale.props()["errors"]["form"].is_string());

    admin.post(&format!("/node/{id}/delete"), json!({})).await;
    assert_eq!(visitor.get("/hello").await.status, StatusCode::NOT_FOUND);
    assert_eq!(visitor.get("/").await.props()["nodes"], json!([]));
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn content_cannot_break_out_of_the_page_data(db: PgPool) {
    let visitor = Client::site(&db).await;
    visitor
        .log_in("admin")
        .await
        .post("/node/add/article", article("Hi </script>", None))
        .await;
    let page = visitor
        .send(Request::get("/hello").body(Body::empty()).unwrap())
        .await;
    assert!(page.body.contains("Hi \\u003c/script>"));
    assert!(!page.body.contains("Hi </script>"));
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn pages_are_closed_without_permission(db: PgPool) {
    let visitor = Client::site(&db).await;
    User::create(&db, "member", PASSWORD, &[]).await.unwrap();
    let member = visitor.log_in("member").await;
    for client in [&visitor, &member] {
        for url in [
            "/admin/types",
            "/admin/types/page",
            "/admin/views",
            "/admin/add-view",
            "/admin/menus",
            "/admin/blocks",
            "/admin/site",
            "/admin/menus/main",
            "/admin/permissions",
            "/admin/people",
            "/node/add/article",
        ] {
            assert_eq!(client.get(url).await.status, StatusCode::FORBIDDEN, "{url}");
        }
        for (url, body) in [
            ("/node/add/article", article("No", None)),
            (
                "/admin/types",
                json!({ "id": "x", "label": "X", "fields": [] }),
            ),
            ("/admin/roles", json!({ "id": "x", "label": "X" })),
            ("/admin/roles/administrator/delete", json!({})),
            (
                "/admin/permissions",
                json!({ "role": "anonymous", "permission": "bypass node access", "granted": true }),
            ),
            (
                "/admin/people",
                json!({ "name": "x", "password": PASSWORD }),
            ),
            ("/admin/people/1", json!({ "active": false })),
            ("/admin/people/1/delete", json!({ "content": "keep" })),
            ("/user/account/close", json!({ "password": PASSWORD })),
        ] {
            assert_eq!(
                client.post(url, body).await.status,
                StatusCode::FORBIDDEN,
                "{url}"
            );
        }
    }
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn roles_open_pages_for_the_people_who_have_them(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    admin
        .post(
            "/admin/people",
            json!({ "name": "ada", "password": PASSWORD }),
        )
        .await;
    admin
        .post("/admin/roles", json!({ "id": "writer", "label": "Writer" }))
        .await;
    let change = |granted| json!({ "role": "writer", "permission": "create article content", "granted": granted });
    admin.post("/admin/permissions", change(true)).await;
    let people = admin.get("/admin/people").await.props();
    let ada = people["users"]
        .as_array()
        .unwrap()
        .iter()
        .find(|user| user["name"] == "ada");
    let ada_url = format!("/admin/people/{}", ada.unwrap()["id"]);
    admin.post(&ada_url, json!({ "roles": ["writer"] })).await;

    let ada = visitor.log_in("ada").await;
    assert_eq!(ada.get("/node/add/article").await.status, StatusCode::OK);
    assert_eq!(
        ada.get("/node/add/page").await.status,
        StatusCode::FORBIDDEN
    );
    admin.post("/admin/permissions", change(false)).await;
    assert_eq!(
        ada.get("/node/add/article").await.status,
        StatusCode::FORBIDDEN
    );

    admin.post(&ada_url, json!({ "active": false })).await;
    assert_eq!(ada.get("/").await.props()["user"], Value::Null);
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn managing_users_does_not_allow_handing_out_roles(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    admin
        .post(
            "/admin/roles",
            json!({ "id": "support", "label": "Support" }),
        )
        .await;
    let grant = json!({ "role": "support", "permission": "administer users", "granted": true });
    admin.post("/admin/permissions", grant).await;
    let support = drust_auth::RoleId::new("support").unwrap();
    User::create(&db, "helper", PASSWORD, &[support])
        .await
        .unwrap();
    let friend = User::create(&db, "friend", PASSWORD, &[]).await.unwrap();

    let helper = visitor.log_in("helper").await;
    let url = format!("/admin/people/{}", friend.0);
    let reply = helper
        .post(&url, json!({ "roles": ["administrator"] }))
        .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    assert_eq!(
        helper.post(&url, json!({ "active": false })).await.status,
        StatusCode::SEE_OTHER
    );
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn closing_the_site_to_visitors_applies_to_cached_pages(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    assert_eq!(visitor.get("/").await.status, StatusCode::OK);
    let revoke = json!({ "role": "anonymous", "permission": "access content", "granted": false });
    admin.post("/admin/permissions", revoke).await;
    assert_eq!(visitor.get("/").await.status, StatusCode::FORBIDDEN);
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn other_websites_cannot_make_changes(db: PgPool) {
    let admin = Client::site(&db).await.log_in("admin").await;
    for (name, value, status) in [
        ("sec-fetch-site", "cross-site", StatusCode::FORBIDDEN),
        ("sec-fetch-site", "same-site", StatusCode::FORBIDDEN),
        ("origin", "https://evil.example", StatusCode::FORBIDDEN),
        ("origin", "null", StatusCode::FORBIDDEN),
        ("origin", "https://site.example", StatusCode::SEE_OTHER),
    ] {
        let request = Request::post("/user/logout").header("host", "site.example");
        let reply = admin
            .send(request.header(name, value).body(Body::empty()).unwrap())
            .await;
        assert_eq!(reply.status, status, "{name}: {value}");
    }
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn an_outdated_frontend_is_reloaded(db: PgPool) {
    let visitor = Client::site(&db).await;
    let request = Request::get("/?a=b")
        .header("x-inertia", "true")
        .header("x-inertia-version", "old");
    let reply = visitor.send(request.body(Body::empty()).unwrap()).await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
}

async fn html(client: &Client, url: &str) -> Reply {
    client
        .send(Request::get(url).body(Body::empty()).unwrap())
        .await
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn anonymous_pages_are_rendered_once(db: PgPool) {
    let renders = Arc::new(AtomicUsize::new(0));
    let counter = renders.clone();
    let render = move || async move {
        counter.fetch_add(1, Ordering::SeqCst);
        axum::Json(json!({ "head": ["<title>Hi</title>"], "body": "<p>Rendered</p>" }))
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let stub = Router::new().route("/render", axum::routing::post(render));
    tokio::spawn(async move { axum::serve(listener, stub).await });

    let mut visitor = Client::site(&db).await;
    let app = App::new(db, Arc::new(InMemory::new()), Assets::default(), true).unwrap();
    visitor.router = router(app.with_renderer(Renderer::new(&url).unwrap()));
    for _ in 0..2 {
        let page = html(&visitor, "/").await;
        assert!(page.body.contains("<p>Rendered</p>") && page.body.contains("<title>Hi</title>"));
    }
    // Pages with someone's details on them never leave this server.
    let admin = visitor.log_in("admin").await;
    assert!(html(&admin, "/").await.body.contains("data-page"));
    assert_eq!(renders.load(Ordering::SeqCst), 1);
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn pages_work_while_the_renderer_is_down(db: PgPool) {
    let mut visitor = Client::site(&db).await;
    let app = App::new(db, Arc::new(InMemory::new()), Assets::default(), true).unwrap();
    let renderer = Renderer::new("http://127.0.0.1:1").unwrap();
    visitor.router = router(app.with_renderer(renderer));
    let page = html(&visitor, "/").await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains("data-page"));
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn only_a_trusted_proxy_can_say_where_visitors_are(db: PgPool) {
    let mut visitor = Client::site(&db).await;
    let guess = |from: &str| {
        Request::post("/user/login")
            .header("x-inertia", "true")
            .header("x-forwarded-for", format!("198.51.100.9, {from}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(r#"{"name":"admin","password":"wrong"}"#))
            .unwrap()
    };
    let message = |reply: Reply| reply.props()["errors"]["name"].to_string();
    for n in 0..5 {
        assert!(
            message(visitor.send(guess(&format!("203.0.113.{n}"))).await).contains("incorrect")
        );
    }
    // Claiming a new address each time did not help.
    assert!(message(visitor.send(guess("203.0.113.9")).await).contains("Too many"));

    let app = App::new(db, Arc::new(InMemory::new()), Assets::default(), true)
        .unwrap()
        .behind_proxy();
    visitor.router = router(app);
    assert!(message(visitor.send(guess("203.0.113.9")).await).contains("incorrect"));
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn changing_a_content_type_updates_cached_pages(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    admin
        .post("/node/add/article", article("First", None))
        .await;
    assert_eq!(
        visitor.get("/hello").await.props()["fields"][0]["label"],
        "Body"
    );

    let url = "/admin/types/article";
    let original = admin.get(url).await.props()["type"].take();
    let mut changed = original.clone();
    changed["fields"][0]["label"] = json!("Story");
    let body = json!({ "original": original, "changed": changed });
    assert_eq!(
        visitor.post(url, body.clone()).await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        admin.post(url, body.clone()).await.status,
        StatusCode::SEE_OTHER
    );
    assert_eq!(
        visitor.get("/hello").await.props()["fields"][0]["label"],
        "Story"
    );
    // The same form again is now out of date.
    let outdated = admin.post(url, body).await;
    assert!(outdated.props()["errors"]["form"].is_string());
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn earlier_versions_can_be_seen_and_restored(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    let mut draft = article("Secret draft", None);
    draft["state"] = json!("draft");
    admin.post("/node/add/article", draft).await;
    let id = admin.get("/hello").await.props()["node"]["id"].to_string();
    let edit = format!("/node/{id}/edit");
    let revision = admin.get(&edit).await.props()["node"]["revision"].as_i64();
    admin.post(&edit, article("Public", revision)).await;

    let history = format!("/node/{id}/history");
    let revisions = admin.get(&history).await.props()["revisions"].take();
    assert_eq!(revisions[0]["isCurrent"], true);
    assert_eq!(revisions[1]["title"], "Secret draft");
    let old = format!("{history}/{}", revisions[1]["id"]);

    // With access to the history, visitors still cannot see the draft.
    assert_eq!(visitor.get(&history).await.status, StatusCode::FORBIDDEN);
    let grant = json!({ "role": "anonymous", "permission": "view all revisions", "granted": true });
    admin.post("/admin/permissions", grant).await;
    let seen = visitor.get(&history).await.props()["revisions"].take();
    assert_eq!(seen.as_array().unwrap().len(), 1);
    assert_eq!(visitor.get(&old).await.status, StatusCode::FORBIDDEN);
    let restore = format!("{old}/restore");
    assert_eq!(
        visitor.post(&restore, json!({})).await.status,
        StatusCode::FORBIDDEN
    );

    assert_eq!(
        admin.post(&restore, json!({})).await.location.as_deref(),
        Some("/hello")
    );
    // Restoring the draft's text does not unpublish the page.
    assert_eq!(
        visitor.get("/hello").await.props()["node"]["title"],
        "Secret draft"
    );
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn formatted_text_is_cleaned(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    admin
        .post("/node/add/article", article("First", None))
        .await;
    let field = visitor.get("/hello").await.props()["fields"][0].take();
    assert_eq!(field["formatter"], "Html");
    assert_eq!(field["values"][0]["value"], "<p>Hi</p>");
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn terms_link_content_together(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    admin
        .post("/admin/taxonomy/tags", json!({ "name": "Rust" }))
        .await;
    let term = admin.get("/admin/taxonomy/tags").await.props()["terms"][0].take();
    let mut node = article("First", None);
    node["fields"]["tags"] = json!([{ "type": "ref", "value": term["id"] }]);
    assert_eq!(
        admin.post("/node/add/article", node).await.status,
        StatusCode::SEE_OTHER
    );

    let link = |page: Value| page["fields"][1]["terms"][0].clone();
    assert_eq!(link(visitor.get("/hello").await.props())["name"], "Rust");
    let url = term["url"].as_str().unwrap();
    assert_eq!(visitor.get(url).await.props()["nodes"][0]["title"], "First");

    // Cached pages follow the term.
    let manage = format!("/admin/terms/{}", term["id"]);
    admin.post(&manage, json!({ "name": "Ferris" })).await;
    assert_eq!(link(visitor.get("/hello").await.props())["name"], "Ferris");
    assert_eq!(visitor.get(url).await.props()["label"], "Ferris");
    admin.post(&format!("{manage}/delete"), json!({})).await;
    assert_eq!(
        visitor.get("/hello").await.props()["fields"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(visitor.get(url).await.status, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn terms_are_managed_per_vocabulary(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    admin
        .post(
            "/admin/taxonomy",
            json!({ "id": "places", "label": "Places" }),
        )
        .await;
    User::create(&db, "ada", PASSWORD, &[]).await.unwrap();
    let ada = visitor.log_in("ada").await;
    assert_eq!(
        ada.get("/admin/taxonomy").await.status,
        StatusCode::FORBIDDEN
    );
    let permission = "manage terms in tags";
    let grant = json!({ "role": "authenticated", "permission": permission, "granted": true });
    admin.post("/admin/permissions", grant).await;

    let name = json!({ "name": "Rust" });
    assert_eq!(
        ada.get("/admin/taxonomy").await.props()["vocabularies"][0]["id"],
        "tags"
    );
    assert_eq!(
        ada.post("/admin/taxonomy/tags", name.clone()).await.status,
        StatusCode::SEE_OTHER
    );
    assert_eq!(
        ada.post("/admin/taxonomy/places", name).await.status,
        StatusCode::FORBIDDEN
    );
    let vocabulary = json!({ "id": "mine", "label": "Mine" });
    assert_eq!(
        ada.post("/admin/taxonomy", vocabulary).await.status,
        StatusCode::FORBIDDEN
    );
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn views_list_content_at_their_path(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    for title in ["One", "Two", "Three"] {
        let mut node = article(title, None);
        node["alias"] = json!("");
        admin.post("/node/add/article", node).await;
    }
    let view = json!({
        "id": "news",
        "label": "News",
        "path": "/news",
        "permission": null,
        "content_type": "article",
        "filters": [],
        "sort": { "by": "created", "descending": true },
        "page_size": 2,
    });
    let preview = admin.post("/admin/view-preview", view.clone()).await;
    assert_eq!(
        serde_json::from_str::<Value>(&preview.body).unwrap()["total"],
        3
    );
    let save =
        |original: Value, changed: &Value| json!({ "original": original, "changed": changed });
    for url in ["/admin/view-preview", "/admin/views/news/delete"] {
        assert_eq!(
            visitor.post(url, view.clone()).await.status,
            StatusCode::FORBIDDEN,
            "{url}"
        );
    }
    let create = save(Value::Null, &view);
    assert_eq!(
        visitor.post("/admin/views", create.clone()).await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        admin.post("/admin/views", create).await.status,
        StatusCode::SEE_OTHER
    );

    let page = visitor.get("/news").await.props();
    assert_eq!(
        (&page["nodes"][0]["title"], &page["pages"]),
        (&json!("Three"), &json!(2))
    );
    assert_eq!(
        visitor.get("/news?page=2").await.props()["nodes"][0]["title"],
        "One"
    );
    assert_eq!(
        visitor.get("/news?page=3").await.status,
        StatusCode::NOT_FOUND
    );
    for page in ["0", "abc", "-1", ""] {
        let url = format!("/news?page={page}");
        assert_eq!(
            visitor.get(&url).await.status,
            StatusCode::NOT_FOUND,
            "{url}"
        );
    }

    // New content, and changes to the view, show up on cached pages.
    let mut node = article("Four", None);
    node["alias"] = json!("");
    admin.post("/node/add/article", node).await;
    assert_eq!(
        visitor.get("/news").await.props()["nodes"][0]["title"],
        "Four"
    );
    let mut closed = view.clone();
    closed["permission"] = json!("view all revisions");
    admin.post("/admin/views", save(view, &closed)).await;
    assert_eq!(visitor.get("/news").await.status, StatusCode::FORBIDDEN);
    assert_eq!(admin.get("/news").await.status, StatusCode::OK);
    admin.post("/admin/views/news/delete", json!({})).await;
    assert_eq!(admin.get("/news").await.status, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn every_missing_page_says_the_same(db: PgPool) {
    let visitor = Client::site(&db).await;
    for url in ["/missing", "/node/999", "/taxonomy/999"] {
        let reply = visitor.get(url).await;
        assert_eq!(reply.status, StatusCode::NOT_FOUND, "{url}");
        assert_eq!(
            reply.props()["message"],
            "This page does not exist.",
            "{url}"
        );
    }
}

async fn upload(client: &Client, name: &str, alt: &str, bytes: &[u8]) -> Reply {
    let part = |name: &str| format!("--x\r\ncontent-disposition: form-data; name=\"{name}\"");
    let mut body = format!("{}\r\n\r\n{alt}\r\n", part("alt")).into_bytes();
    body.extend(format!("{}; filename=\"{name}\"\r\n\r\n", part("file")).into_bytes());
    body.extend(bytes);
    body.extend(b"\r\n--x--\r\n");
    let request = Request::post("/admin/media/items")
        .header(header::CONTENT_TYPE, "multipart/form-data; boundary=x");
    client.send(request.body(Body::from(body)).unwrap()).await
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn files_are_public_but_the_library_is_not(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    User::create(&db, "ada", PASSWORD, &[]).await.unwrap();
    let ada = visitor.log_in("ada").await;

    let reply = upload(&admin, "notes.txt", "", b"hello").await;
    let item: Value = serde_json::from_str(&reply.body).unwrap();
    assert_eq!(
        html(&visitor, item["url"].as_str().unwrap()).await.body,
        "hello"
    );
    assert_eq!(
        upload(&ada, "notes.txt", "", b"hello").await.status,
        StatusCode::FORBIDDEN
    );
    let page = format!("/admin/media/{}", item["id"]);
    for url in ["/admin/media", "/admin/media/items", &page] {
        assert_eq!(admin.get(url).await.status, StatusCode::OK, "{url}");
        assert_eq!(ada.get(url).await.status, StatusCode::FORBIDDEN, "{url}");
        assert_eq!(
            visitor.get(url).await.status,
            StatusCode::FORBIDDEN,
            "{url}"
        );
    }
    let change = json!({ "name": "Mine", "alt": "" });
    assert_eq!(ada.post(&page, change).await.status, StatusCode::FORBIDDEN);
    let delete = format!("{page}/delete");
    assert_eq!(
        ada.post(&delete, json!({})).await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        admin.post(&delete, json!({})).await.status,
        StatusCode::SEE_OTHER
    );
    let gone = html(&visitor, item["url"].as_str().unwrap()).await;
    assert_eq!(gone.status, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn refused_uploads_say_why(db: PgPool) {
    let admin = Client::site(&db).await.log_in("admin").await;
    let large = vec![0; 26 * 1024 * 1024];
    for (name, bytes, message) in [
        ("page.html", &b"<script>"[..], "Choose"),
        ("big.pdf", &large, "too large"),
    ] {
        let reply = upload(&admin, name, "", bytes).await;
        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(reply.body.contains(message), "{}", reply.body);
    }
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn content_can_use_media(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    let reply = upload(&admin, "notes.txt", "", b"hello").await;
    let id = serde_json::from_str::<Value>(&reply.body).unwrap()["id"].take();

    let url = "/admin/types/article";
    let original = admin.get(url).await.props()["type"].take();
    let mut changed = original.clone();
    let field = json!({ "name": "files", "label": "Files", "field_type": "media" });
    changed["fields"].as_array_mut().unwrap().push(field);
    admin
        .post(url, json!({ "original": original, "changed": changed }))
        .await;
    let mut node = article("First", None);
    node["fields"]["files"] = json!([{ "type": "ref", "value": id }]);
    assert_eq!(
        admin.post("/node/add/article", node).await.status,
        StatusCode::SEE_OTHER
    );

    let name = |page: Value| page["fields"][1]["media"][0]["name"].clone();
    assert_eq!(name(visitor.get("/hello").await.props()), "notes");
    let item = format!("/admin/media/{id}");
    assert_eq!(
        admin.get(&item).await.props()["usedBy"][0]["title"],
        "First"
    );
    admin.post(&item, json!({ "name": "Minutes" })).await;
    assert_eq!(name(visitor.get("/hello").await.props()), "Minutes");
    // A file that pages use is not deleted behind their backs.
    let refused = admin.post(&format!("{item}/delete"), json!({})).await;
    assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        refused.props()["errors"]["form"],
        "This file is used by \u{201c}First\u{201d}. Remove it from there first."
    );
    assert_eq!(name(visitor.get("/hello").await.props()), "Minutes");
    // Once nothing uses it, it can go.
    let id = admin.get("/hello").await.props()["node"]["id"].to_string();
    let edit = format!("/node/{id}/edit");
    let revision = admin.get(&edit).await.props()["node"]["revision"].as_i64();
    admin.post(&edit, article("First", revision)).await;
    let deleted = admin.post(&format!("{item}/delete"), json!({})).await;
    assert_eq!(deleted.status, StatusCode::SEE_OTHER);
    assert_eq!(admin.get(&item).await.status, StatusCode::NOT_FOUND);
}

fn png(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::RgbImage::new(width, height)
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    bytes.into_inner()
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn styled_images_are_made_for_current_links_only(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    User::create(&db, "ada", PASSWORD, &[]).await.unwrap();
    let ada = visitor.log_in("ada").await;
    let reply = upload(&admin, "fjord.png", "A fjord", &png(1000, 500)).await;
    let id = serde_json::from_str::<Value>(&reply.body).unwrap()["id"].take();
    let page = format!("/admin/media/{id}");
    let link = |props: Value| {
        let name = props["item"]["url"].as_str().unwrap().rsplit('/').next();
        let key = name.unwrap().split('-').next().unwrap().to_owned();
        let preview = props["preview"].as_str().unwrap().to_owned();
        (key, preview)
    };
    let (key, old) = link(admin.get(&page).await.props());
    assert!(
        old.starts_with(&format!("/files/styles/thumbnail/{key}-")),
        "{old}"
    );

    let styled = html(&visitor, &old).await;
    assert_eq!(styled.status, StatusCode::OK);
    let again = html(&visitor, &old).await;
    assert_eq!(again.bytes, styled.bytes);
    assert!(styled.bytes.starts_with(&[0xff, 0xd8]));
    for url in [
        old.replace("thumbnail", "nothing"),
        old.replace(&key, "0000"),
        old.replace(".jpg", ".gif"),
    ] {
        assert_eq!(
            html(&visitor, &url).await.status,
            StatusCode::NOT_FOUND,
            "{url}"
        );
    }

    let focal = format!("{page}/focal-point");
    let point = json!({ "x": 0.25, "y": 0.75 });
    assert_eq!(
        ada.post(&focal, point.clone()).await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        visitor.post(&focal, point.clone()).await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        admin.post(&focal, point).await.status,
        StatusCode::SEE_OTHER
    );
    let moved = admin.get(&page).await.props();
    assert_eq!(moved["item"]["focalPoint"], json!([0.25, 0.75]));
    let (_, new) = link(moved);
    assert_ne!(old, new);
    assert_eq!(html(&visitor, &new).await.status, StatusCode::OK);
    assert_eq!(html(&visitor, &old).await.status, StatusCode::NOT_FOUND);

    let wrong = admin.post(&focal, json!({ "x": 2, "y": 0.5 })).await;
    assert_eq!(wrong.status, StatusCode::UNPROCESSABLE_ENTITY);

    let notes = upload(&admin, "notes.txt", "", b"hello").await;
    let notes: Value = serde_json::from_str(&notes.body).unwrap();
    let url = format!(
        "/files/styles/thumbnail/{}",
        notes["url"].as_str().unwrap().rsplit('/').next().unwrap()
    );
    assert_eq!(html(&visitor, &url).await.status, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn only_those_who_may_manage_image_styles(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    User::create(&db, "ada", PASSWORD, &[]).await.unwrap();
    let ada = visitor.log_in("ada").await;
    let style =
        json!({ "id": "banner", "label": "Banner", "width": 1200, "height": 300, "crop": true });
    let change = json!({ "original": style, "changed": style });
    for client in [&visitor, &ada] {
        assert_eq!(
            client.get("/admin/media/styles").await.status,
            StatusCode::FORBIDDEN
        );
        for (url, body) in [
            ("/admin/media/styles", style.clone()),
            ("/admin/media/styles/thumbnail", change.clone()),
            ("/admin/media/styles/thumbnail/delete", json!({})),
        ] {
            assert_eq!(
                client.post(url, body).await.status,
                StatusCode::FORBIDDEN,
                "{url}"
            );
        }
    }
    let props = admin.get("/admin/media/styles").await.props();
    assert_eq!(props["styles"].as_array().unwrap().len(), 4);

    let created = admin.post("/admin/media/styles", style.clone()).await;
    assert_eq!(created.status, StatusCode::SEE_OTHER);
    let invalid =
        json!({ "id": "small", "label": "Small", "width": 5, "height": null, "crop": true });
    let refused = admin.post("/admin/media/styles", invalid).await;
    assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(refused.body.contains("width") && refused.body.contains("height"));
    let taken = admin.post("/admin/media/styles", style.clone()).await;
    assert_eq!(taken.status, StatusCode::UNPROCESSABLE_ENTITY);

    let wider =
        json!({ "id": "banner", "label": "Banner", "width": 1400, "height": 300, "crop": true });
    let edit = json!({ "original": style, "changed": wider });
    let url = "/admin/media/styles/banner";
    assert_eq!(
        admin.post(url, edit.clone()).await.status,
        StatusCode::SEE_OTHER
    );
    assert_eq!(
        admin.post(url, edit).await.status,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let gone = admin
        .post("/admin/media/styles/banner/delete", json!({}))
        .await;
    assert_eq!(gone.status, StatusCode::SEE_OTHER);
    let props = admin.get("/admin/media/styles").await.props();
    assert_eq!(props["styles"].as_array().unwrap().len(), 4);
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn a_style_in_use_cannot_be_deleted(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    let url = "/admin/types/article";
    let original = admin.get(url).await.props()["type"].take();
    let mut changed = original.clone();
    let field = json!({
        "name": "files", "label": "Files", "field_type": "media", "image_style": "thumbnail"
    });
    changed["fields"].as_array_mut().unwrap().push(field);
    let saved = admin
        .post(url, json!({ "original": original, "changed": changed }))
        .await;
    assert_eq!(saved.status, StatusCode::SEE_OTHER);

    let label = original["label"].as_str().unwrap();
    let delete = "/admin/media/styles/thumbnail/delete";
    let refused = admin.post(delete, json!({})).await;
    assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(refused.body.contains(label), "{}", refused.body);
    let props = admin.get("/admin/media/styles").await.props();
    assert_eq!(props["styles"][2]["usedBy"], json!([label]));

    // Styles that do not exist, or on other kinds of fields, are refused.
    let mut unknown = changed.clone();
    unknown["fields"][2]["image_style"] = json!("nothing");
    let reply = admin
        .post(url, json!({ "original": changed, "changed": unknown }))
        .await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(reply.body.contains("fields.2.image_style"));

    let mut free = changed.clone();
    free["fields"][2]
        .as_object_mut()
        .unwrap()
        .remove("image_style");
    admin
        .post(url, json!({ "original": changed, "changed": free }))
        .await;
    assert_eq!(
        admin.post(delete, json!({})).await.status,
        StatusCode::SEE_OTHER
    );
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn media_fields_show_images_in_their_style(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    let reply = upload(&admin, "fjord.png", "A fjord", &png(1000, 500)).await;
    let id = serde_json::from_str::<Value>(&reply.body).unwrap()["id"].take();
    let url = "/admin/types/article";
    let original = admin.get(url).await.props()["type"].take();
    let mut changed = original.clone();
    let field = json!({
        "name": "files", "label": "Files", "field_type": "media", "image_style": "medium"
    });
    changed["fields"].as_array_mut().unwrap().push(field);
    admin
        .post(url, json!({ "original": original, "changed": changed }))
        .await;
    let mut node = article("First", None);
    node["fields"]["files"] = json!([{ "type": "ref", "value": id }]);
    admin.post("/node/add/article", node).await;

    let shown = |page: Value| page["fields"][1]["media"][0].clone();
    let media = shown(visitor.get("/hello").await.props());
    let link = media["url"].as_str().unwrap().to_owned();
    assert!(link.starts_with("/files/styles/medium/"), "{link}");
    assert_eq!(
        (media["width"].clone(), media["height"].clone()),
        (json!(400), json!(200))
    );
    assert_eq!(media["srcset"], "");
    assert_eq!(html(&visitor, &link).await.status, StatusCode::OK);

    // A changed style gives a new link, also on pages that were cached.
    let styles = admin.get("/admin/media/styles").await.props();
    let medium = styles["styles"][1]["style"].clone();
    let mut smaller = medium.clone();
    smaller["width"] = json!(300);
    admin
        .post(
            "/admin/media/styles/medium",
            json!({ "original": medium, "changed": smaller }),
        )
        .await;
    let media = shown(visitor.get("/hello").await.props());
    assert_ne!(media["url"], link.as_str());
    assert_eq!(media["width"], 300);
    assert_eq!(html(&visitor, &link).await.status, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn images_in_text_follow_the_library(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbImage::new(10, 10)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let reply = upload(&admin, "fjord.png", "A \"fjord\"", &png.into_inner()).await;
    let item: Value = serde_json::from_str(&reply.body).unwrap();
    let id = &item["id"];

    let mut node = article("First", None);
    let text = format!(r#"<p>Look:</p><img data-media="{id}">"#);
    node["fields"]["body"] = json!([{ "type": "html", "value": text }]);
    admin.post("/node/add/article", node).await;
    let body = |page: Value| {
        page["fields"][0]["values"][0]["value"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let shown = body(visitor.get("/hello").await.props());
    assert!(shown.contains(item["url"].as_str().unwrap()), "{shown}");
    assert!(shown.contains(r#"alt="A &quot;fjord&quot;""#), "{shown}");

    let manage = format!("/admin/media/{id}");
    assert_eq!(admin.get(&manage).await.props()["uses"], 1);
    admin
        .post(&manage, json!({ "name": "Fjord", "alt": "Blue water" }))
        .await;
    assert!(body(visitor.get("/hello").await.props()).contains("Blue water"));
    // Text that shows the image uses it, so the file stays until the text
    // does not.
    let refused = admin.post(&format!("{manage}/delete"), json!({})).await;
    assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
    let node_id = admin.get("/hello").await.props()["node"]["id"].to_string();
    let edit = format!("/node/{node_id}/edit");
    let revision = admin.get(&edit).await.props()["node"]["revision"].as_i64();
    let mut plain = article("First", revision);
    plain["fields"]["body"] = json!([{ "type": "html", "value": "<p>Look:</p>" }]);
    admin.post(&edit, plain).await;
    let deleted = admin.post(&format!("{manage}/delete"), json!({})).await;
    assert_eq!(deleted.status, StatusCode::SEE_OTHER);
    assert_eq!(body(visitor.get("/hello").await.props()), "<p>Look:</p>");
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn menus_are_changed_by_those_who_may(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    let menu = json!({ "id": "footer", "label": "Footer", "links": [] });
    let create = json!({ "original": null, "changed": menu });
    assert_eq!(
        visitor.post("/admin/menus", create.clone()).await.status,
        StatusCode::FORBIDDEN
    );
    let reply = admin.post("/admin/menus", create).await;
    assert_eq!(reply.location.as_deref(), Some("/admin/menus/footer"));

    admin
        .post("/node/add/article", article("First", None))
        .await;
    let found = admin.get("/admin/content-search?text=FIR").await.body;
    let id = serde_json::from_str::<Value>(&found).unwrap()[0]["id"].take();
    let mut changed = menu.clone();
    let target = json!({ "kind": "node", "value": id });
    changed["links"] = json!([{ "label": "Read", "target": target, "children": [] }]);
    let change = json!({ "original": menu, "changed": changed });
    assert_eq!(
        admin.post("/admin/menus", change.clone()).await.status,
        StatusCode::SEE_OTHER
    );
    let props = admin.get("/admin/menus/footer").await.props();
    assert_eq!(props["options"]["nodes"][0]["title"], "First");
    assert!(admin.post("/admin/menus", change).await.props()["errors"]["form"].is_string());

    let delete = "/admin/menus/footer/delete";
    assert_eq!(
        visitor.post(delete, json!({})).await.status,
        StatusCode::FORBIDDEN
    );
    admin.post(delete, json!({})).await;
    assert_eq!(
        admin.get("/admin/menus/footer").await.status,
        StatusCode::NOT_FOUND
    );
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn blocks_surround_public_pages(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    admin
        .post("/node/add/article", article("First", None))
        .await;
    let titles = |page: Value| {
        let blocks = page["blocks"].as_array().unwrap().clone();
        blocks
            .iter()
            .map(|block| block["title"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    let home = visitor.get("/").await.props();
    assert_eq!(home["blocks"][0]["props"]["links"][0]["label"], "Home");
    assert_eq!(
        admin.get("/admin/blocks").await.props()["blocks"],
        Value::Null
    );

    let block = |title: &str, content_types: Value| {
        json!({
            "title": title,
            "region": "sidebar",
            "block_type": "text",
            "settings": { "text": "<p>Hi</p>" },
            "show": { "paths": [], "roles": [], "content_types": content_types },
        })
    };
    let original = admin.get("/admin/blocks").await.props()["placed"].take();
    let changed = json!([
        block("All", json!([])),
        block("Articles", json!(["article"]))
    ]);
    let change = json!({ "original": original, "changed": changed });
    // Content types and roles that do not exist are mistakes, not wishes.
    let mut wrong = block("Wrong", json!(["nonexistent"]));
    wrong["show"]["roles"] = json!(["nobody"]);
    let reply = admin
        .post(
            "/admin/blocks",
            json!({ "original": original, "changed": [wrong] }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    let errors = reply.props()["errors"].clone();
    assert_eq!(
        errors["blocks.0.content_types"],
        "Choose content types that exist."
    );
    assert_eq!(errors["blocks.0.roles"], "Choose roles that exist.");
    assert_eq!(
        visitor.post("/admin/blocks", change.clone()).await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        admin.post("/admin/blocks", change).await.status,
        StatusCode::SEE_OTHER
    );

    // Cached pages change too, and errors keep the site around them.
    assert_eq!(titles(visitor.get("/").await.props()), ["All"]);
    assert_eq!(
        titles(visitor.get("/hello").await.props()),
        ["All", "Articles"]
    );
    assert_eq!(titles(visitor.get("/missing").await.props()), ["All"]);
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn the_front_page_can_be_chosen(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    admin
        .post("/node/add/article", article("Welcome", None))
        .await;
    let node = admin.get("/hello").await.props()["node"].take();
    assert_eq!(visitor.get("/").await.props()["site"]["name"], "drust");

    let original = admin.get("/admin/site").await.props()["settings"].take();
    let front_page = json!({ "kind": "node", "value": node["id"] });
    let changed = json!({ "name": "Fjord News", "front_page": front_page });
    let change = json!({ "original": original, "changed": changed });
    assert_eq!(
        visitor.post("/admin/site", change.clone()).await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        admin.post("/admin/site", change).await.status,
        StatusCode::SEE_OTHER
    );
    let page = visitor.get("/").await.props();
    assert_eq!(
        (&page["site"]["name"], &page["node"]["title"]),
        (&json!("Fjord News"), &json!("Welcome"))
    );

    // Without its content, the front page shows what is newest.
    admin
        .post(&format!("/node/{}/delete", node["id"]), json!({}))
        .await;
    let page = visitor.get("/").await;
    assert_eq!(
        (page.status, &page.props()["nodes"]),
        (StatusCode::OK, &json!([]))
    );
}

/// The states that buttons lead to, from the changes the server offers.
fn state_ids(changes: &Value) -> Value {
    let states = changes
        .as_array()
        .unwrap()
        .iter()
        .map(|change| change["state"].clone());
    Value::Array(states.collect())
}

/// Turns on moderation for articles, and adds someone who may only edit them.
async fn moderated_site(db: &PgPool) -> (Client, Client, Client) {
    let visitor = Client::site(db).await;
    let admin = visitor.log_in("admin").await;
    let url = "/admin/types/article";
    let original = admin.get(url).await.props()["type"].take();
    let mut changed = original.clone();
    changed["workflow"] = json!("editorial");
    admin
        .post(url, json!({ "original": original, "changed": changed }))
        .await;
    admin
        .post("/admin/roles", json!({ "id": "writer", "label": "Writer" }))
        .await;
    // The same as what the editorial workflow gave to editors before.
    let editing = [
        "create article content",
        "edit any article content",
        "use editorial transition create_draft",
        "use editorial transition submit",
        "use editorial transition send_back",
        "use editorial transition restore",
    ];
    for permission in editing {
        let grant = json!({ "role": "writer", "permission": permission, "granted": true });
        admin.post("/admin/permissions", grant).await;
    }
    let writer = drust_auth::RoleId::new("writer").unwrap();
    User::create(db, "ada", PASSWORD, &[writer]).await.unwrap();
    let ada = visitor.log_in("ada").await;
    (visitor, admin, ada)
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn writers_cannot_change_what_is_live(db: PgPool) {
    let (visitor, admin, ada) = moderated_site(&db).await;
    let post = "/node/add/article";
    assert_eq!(
        ada.post(post, article("Mine", None)).await.status,
        StatusCode::FORBIDDEN
    );
    admin.post(post, article("Live", None)).await;
    let id = visitor.get("/hello").await.props()["node"]["id"].to_string();
    let edit = format!("/node/{id}/edit");
    let form = ada.get(&edit).await.props();
    assert_eq!(state_ids(&form["states"]), json!(["draft", "review"]));

    let revision = form["node"]["revision"].as_i64();
    let mut change = article("Changed", revision);
    assert_eq!(
        ada.post(&edit, change.clone()).await.status,
        StatusCode::FORBIDDEN
    );
    change["state"] = json!("archived");
    assert_eq!(
        ada.post(&edit, change.clone()).await.status,
        StatusCode::FORBIDDEN
    );
    change["state"] = json!("review");
    let draft = format!("/node/{id}/draft");
    assert_eq!(
        ada.post(&edit, change).await.location.as_deref(),
        Some(draft.as_str())
    );

    // Visitors see neither the draft, nor that there is one.
    let page = visitor.get("/hello").await.props();
    assert_eq!(page["node"]["title"], "Live");
    assert_eq!(page["moderation"]["draft"], Value::Null);
    assert_eq!(visitor.get(&draft).await.status, StatusCode::FORBIDDEN);
    assert_eq!(
        ada.get("/hello").await.props()["moderation"]["draft"],
        "review"
    );

    let revision = admin.get(&draft).await.props()["moderation"]["revision"].take();
    let publish = json!({ "state": "published", "revision": revision });
    let state = format!("/node/{id}/state");
    assert_eq!(
        visitor.post(&state, publish.clone()).await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        ada.post(&state, publish.clone()).await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        admin.post(&state, publish.clone()).await.status,
        StatusCode::SEE_OTHER
    );
    assert_eq!(
        visitor.get("/hello").await.props()["node"]["title"],
        "Changed"
    );
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn reviewers_can_publish_or_send_back_without_editing(db: PgPool) {
    let (visitor, admin, ada) = moderated_site(&db).await;
    let mut node = article("Draft", None);
    node["state"] = json!("review");
    let url = ada.post("/node/add/article", node).await.location.unwrap();
    admin
        .post(
            "/admin/roles",
            json!({ "id": "reviewer", "label": "Reviewer" }),
        )
        .await;
    let reviewing = [
        "use editorial transition publish",
        "view any unpublished content",
    ];
    for permission in reviewing {
        let grant = json!({ "role": "reviewer", "permission": permission, "granted": true });
        admin.post("/admin/permissions", grant).await;
    }
    let role = drust_auth::RoleId::new("reviewer").unwrap();
    User::create(&db, "grace", PASSWORD, &[role]).await.unwrap();
    let grace = visitor.log_in("grace").await;

    let page = grace.get(&url).await.props();
    assert_eq!(
        (&page["canEdit"], &state_ids(&page["moderation"]["changes"])),
        (&json!(false), &json!(["published"]))
    );
    let state = format!("/node/{}/state", page["node"]["id"]);
    let mut revision = page["moderation"]["revision"].clone();
    // Reviewers publish without editing, but they cannot move content around
    // otherwise.
    let back = json!({ "state": "draft", "revision": revision });
    assert_eq!(
        grace.post(&state, back.clone()).await.status,
        StatusCode::FORBIDDEN
    );
    // Someone else sends it back in the meantime.
    assert_eq!(admin.post(&state, back).await.status, StatusCode::SEE_OTHER);
    // What they looked at has changed since.
    assert_eq!(
        grace
            .post(
                &state,
                json!({ "state": "published", "revision": revision })
            )
            .await
            .status,
        StatusCode::CONFLICT
    );
    revision = grace.get(&url).await.props()["moderation"]["revision"].take();
    grace
        .post(
            &state,
            json!({ "state": "published", "revision": revision }),
        )
        .await;
    assert_eq!(visitor.get(&url).await.status, StatusCode::OK);
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn a_live_page_can_be_archived_while_a_draft_waits(db: PgPool) {
    let (visitor, admin, ada) = moderated_site(&db).await;
    admin.post("/node/add/article", article("Live", None)).await;
    let page = admin.get("/hello").await.props();
    let id = &page["node"]["id"];
    let mut draft = article("Draft", page["moderation"]["revision"].as_i64());
    draft["state"] = json!("draft");
    ada.post(&format!("/node/{id}/edit"), draft).await;

    let archive = json!({ "state": "archived", "revision": page["moderation"]["revision"] });
    let state = format!("/node/{id}/state");
    assert_eq!(
        ada.post(&state, archive.clone()).await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        admin.post(&state, archive).await.status,
        StatusCode::SEE_OTHER
    );
    assert_eq!(visitor.get("/hello").await.status, StatusCode::FORBIDDEN);
    // The work on the draft is not lost: it still waits beside the page that
    // was taken offline, which keeps the content it had.
    let page = admin.get("/hello").await.props();
    assert_eq!(page["node"]["title"], "Live");
    assert_eq!(page["moderation"]["draft"], "draft");
    assert_eq!(page["moderation"]["state"], "archived");
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn the_old_path_of_archived_content_is_only_followed_by_those_who_may_see_it(db: PgPool) {
    let (visitor, admin, ada) = moderated_site(&db).await;
    admin.post("/node/add/article", article("Live", None)).await;
    let page = admin.get("/hello").await.props();
    let id = page["node"]["id"].as_i64().unwrap();
    // The path changes, and then the page is archived.
    let mut moved = article("Live", page["moderation"]["revision"].as_i64());
    moved["alias"] = json!("/hello-again");
    let reply = admin.post(&format!("/node/{id}/edit"), moved).await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER, "{}", reply.body);
    let page = admin.get("/hello-again").await.props();
    let archive = json!({ "state": "archived", "revision": page["moderation"]["revision"] });
    let reply = admin.post(&format!("/node/{id}/state"), archive).await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER, "{}", reply.body);

    // Anyone may ask: only those who may see it are sent on.
    assert_eq!(html(&visitor, "/hello").await.status, StatusCode::NOT_FOUND);
    // Ada holds a transition out of the archive, so she may see the page.
    let reply = html(&ada, "/hello").await;
    assert_eq!(reply.status, StatusCode::MOVED_PERMANENTLY);
    assert_eq!(reply.location.as_deref(), Some("/hello-again"));
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn a_role_that_may_only_archive_can_archive_but_not_edit(db: PgPool) {
    let (visitor, admin, _ada) = moderated_site(&db).await;
    admin.post("/node/add/article", article("Live", None)).await;
    admin
        .post(
            "/admin/roles",
            json!({ "id": "archivist", "label": "Archivist" }),
        )
        .await;
    let grant = json!({
        "role": "archivist",
        "permission": "use editorial transition archive",
        "granted": true
    });
    admin.post("/admin/permissions", grant).await;
    // Everyone who creates content has this one, but they cannot use it on
    // content that they cannot edit, unlike archiving, which changes what
    // visitors see.
    let grant = json!({
        "role": "archivist",
        "permission": "use editorial transition create_draft",
        "granted": true
    });
    admin.post("/admin/permissions", grant).await;
    let role = drust_auth::RoleId::new("archivist").unwrap();
    User::create(&db, "ola", PASSWORD, &[role]).await.unwrap();
    let ola = visitor.log_in("ola").await;

    let page = ola.get("/hello").await.props();
    let id = &page["node"]["id"];
    let revision = page["moderation"]["revision"].as_i64();
    assert_eq!(
        page["moderation"]["changes"],
        json!([{ "state": "archived", "label": "Archive", "published": false }])
    );
    // No edit access: not the form, not a change of fields, not a restore.
    let edit = format!("/node/{id}/edit");
    assert_eq!(ola.get(&edit).await.status, StatusCode::FORBIDDEN);
    let mut change = article("Changed", revision);
    change["state"] = json!("archived");
    assert_eq!(ola.post(&edit, change).await.status, StatusCode::FORBIDDEN);
    let history = format!("/node/{id}/history");
    let first = admin.get(&history).await.props()["revisions"][0]["id"].clone();
    let restore = format!("{history}/{first}/restore");
    assert_eq!(
        ola.post(&restore, json!({})).await.status,
        StatusCode::FORBIDDEN
    );
    // Moving it to another state they have no transition for is refused too.
    let state = format!("/node/{id}/state");
    for other in ["review", "draft"] {
        let change = json!({ "state": other, "revision": revision, "note": "Mine now" });
        assert_eq!(
            ola.post(&state, change).await.status,
            StatusCode::FORBIDDEN,
            "{other}"
        );
    }

    let archive = json!({ "state": "archived", "revision": revision, "note": "Outdated" });
    let reply = ola.post(&state, archive).await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER, "{}", reply.body);
    // The archived page is not theirs to see, so they are not sent to an
    // error page: they are told what happened.
    assert_eq!(
        reply.location.as_deref(),
        Some("/admin/content?notice=hidden")
    );
    let list = ola.get("/admin/content?notice=hidden").await.props();
    assert!(
        list["notice"]
            .as_str()
            .unwrap()
            .starts_with("Your change was saved.")
    );
    assert!(ola.get("/admin/content").await.props()["notice"].is_null());
    assert_eq!(visitor.get("/hello").await.status, StatusCode::FORBIDDEN);
    // Only the state changed.
    let page = admin.get("/hello").await.props();
    assert_eq!(page["node"]["title"], "Live");
    assert_eq!(page["moderation"]["state"], "archived");
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn notes_and_the_review_list_are_for_the_team(db: PgPool) {
    let (visitor, admin, ada) = moderated_site(&db).await;
    admin.post("/node/add/article", article("Live", None)).await;
    let page = ada.get("/hello").await.props();
    let mut change = article("Changed", page["moderation"]["revision"].as_i64());
    change["state"] = json!("review");
    change["note"] = json!(" Check the dates ");
    let draft = format!("/node/{}/draft", page["node"]["id"]);
    ada.post(&format!("/node/{}/edit", page["node"]["id"]), change)
        .await;

    let list = admin.get("/admin/content?state=review").await.props();
    assert_eq!(list["nodes"][0]["draft"], "review");
    assert_eq!(
        admin.get(&draft).await.props()["moderation"]["note"],
        "Check the dates"
    );
    let publish = json!({
        "state": "published",
        "revision": admin.get(&draft).await.props()["moderation"]["revision"],
        "note": "Dates are right",
    });
    admin
        .post(&format!("/node/{}/state", page["node"]["id"]), publish)
        .await;
    assert_eq!(
        admin.get("/admin/content?state=review").await.props()["nodes"],
        json!([])
    );
    let history = admin
        .get(&format!("/node/{}/history", page["node"]["id"]))
        .await
        .props();
    assert_eq!(history["revisions"][0]["note"], "Dates are right");

    assert!(!visitor.get("/hello").await.body.contains("Dates are right"));
    User::create(&db, "member", PASSWORD, &[]).await.unwrap();
    let member = visitor.log_in("member").await;
    assert!(!member.get("/hello").await.body.contains("Dates are right"));
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn the_api_ignores_login_cookies(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    admin
        .post("/node/add/article", article("First", None))
        .await;
    let list = html(&visitor, "/api/v1/content/article").await;
    assert!(list.body.contains("First"));
    assert_eq!(
        html(&admin, "/api/v1/media").await.status,
        StatusCode::UNAUTHORIZED
    );
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn tokens_open_the_api_for_their_owner(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    let url = "/user/account/tokens";
    let form = json!({ "name": "App", "read_only": true, "days": 30 });
    assert_eq!(
        visitor.post(url, form.clone()).await.status,
        StatusCode::FORBIDDEN
    );
    let created: Value = serde_json::from_str(&admin.post(url, form).await.body).unwrap();
    let token = created["token"].as_str().unwrap();
    let read = async |value: String| {
        let request = Request::get("/api/v1/media").header(header::AUTHORIZATION, value);
        visitor
            .send(request.body(Body::empty()).unwrap())
            .await
            .status
    };
    assert_eq!(read(format!("Bearer {token}")).await, StatusCode::OK);
    assert_eq!(
        read(format!("Basic {token}")).await,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        read("Bearer wrong".to_owned()).await,
        StatusCode::UNAUTHORIZED
    );

    let account = admin.get("/user/account").await;
    assert!(!account.body.contains(token));
    let delete = format!("{url}/{}/delete", account.props()["tokens"][0]["id"]);
    admin.post(&delete, json!({})).await;
    assert_eq!(
        read(format!("Bearer {token}")).await,
        StatusCode::UNAUTHORIZED
    );
}

async fn person(db: &PgPool, name: &str, email: &str) {
    let user = NewUser {
        name,
        email: Some(email),
        password: PASSWORD,
        roles: &[],
        active: true,
        unverified: false,
    };
    User::create_with(db, user).await.unwrap();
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

/// The path of the only link in an email, after checking that it is for the site.
async fn link(outbox: &Outbox, to: &str) -> String {
    let message = outbox
        .wait_for_to(to)
        .await
        .into_iter()
        .rev()
        .find(|message| message.to == to)
        .unwrap();
    let url = message
        .text
        .split_whitespace()
        .find(|word| word.starts_with("https://"))
        .unwrap();
    url.strip_prefix(SITE_URL).unwrap().to_owned()
}

/// Follows the link in the confirmation email and chooses the password.
async fn confirm_and_choose(visitor: &Client, outbox: &Outbox, to: &str, password: &str) -> Reply {
    let path = link(outbox, to).await;
    let confirmed = visitor.post(&path, json!({})).await;
    assert_eq!(confirmed.status, StatusCode::SEE_OTHER);
    let choose = confirmed.location.unwrap();
    assert!(choose.starts_with("/user/reset/"), "{choose}");
    assert_eq!(visitor.get(&choose).await.props()["signingUp"], true);
    visitor.post(&choose, json!({ "password": password })).await
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn a_forgotten_password_is_reset_by_email(db: PgPool) {
    let (visitor, outbox) = Client::site_with_mail(&db).await;
    person(&db, "ada", "ada@example.com").await;
    let old = visitor.log_in("ada").await;

    let reply = visitor
        .post("/user/password", json!({ "email": "ADA@example.com" }))
        .await;
    assert_eq!(reply.status, StatusCode::OK);
    let path = link(&outbox, "ada@example.com").await;
    assert!(path.starts_with("/user/reset/"));
    assert_eq!(visitor.get(&path).await.status, StatusCode::OK);

    let short = visitor.post(&path, json!({ "password": "short" })).await;
    assert_eq!(short.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(short.props()["errors"]["password"].is_string());
    let reply = visitor
        .post(&path, json!({ "password": "a new password" }))
        .await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER);
    assert_eq!(reply.location.as_deref(), Some("/user/login?notice=reset"));
    assert!(visitor.get("/user/login?notice=reset").await.props()["notice"].is_string());

    // The old session ended, and the new password works.
    assert_eq!(old.get("/user/account").await.status, StatusCode::FORBIDDEN);
    let reply = visitor
        .post(
            "/user/login",
            json!({ "name": "ada", "password": "a new password" }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER);
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn a_reset_email_leaves_no_link_in_the_job_queue(db: PgPool) {
    let (visitor, outbox) = Client::site_with_mail(&db).await;
    person(&db, "ada", "ada@example.com").await;
    visitor
        .post("/user/password", json!({ "email": "ada@example.com" }))
        .await;
    let path = link(&outbox, "ada@example.com").await;
    let token = path.rsplit('/').next().unwrap();
    // The job is deleted once the message is sent, which happens just after
    // the outbox gets it.
    let mut rows = 1;
    for _ in 0..200 {
        rows = sqlx::query_scalar::<_, i64>("SELECT count(*) FROM jobs WHERE jobs::text LIKE $1")
            .bind(format!("%{token}%"))
            .fetch_one(&db)
            .await
            .unwrap();
        if rows == 0 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(rows, 0);
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn a_reset_link_works_once_and_expires(db: PgPool) {
    let (visitor, outbox) = Client::site_with_mail(&db).await;
    person(&db, "ada", "ada@example.com").await;
    let ask = async || {
        visitor
            .post("/user/password", json!({ "email": "ada@example.com" }))
            .await;
        link(&outbox, "ada@example.com").await
    };

    let used = ask().await;
    let form = json!({ "password": "a new password" });
    assert_eq!(
        visitor.post(&used, form.clone()).await.status,
        StatusCode::SEE_OTHER
    );
    let again = visitor.post(&used, form.clone()).await;
    assert_eq!(again.status, StatusCode::OK);
    assert_eq!(again.props()["link"]["url"], "/user/password");
    assert_eq!(
        visitor.get(&used).await.props()["link"]["url"],
        "/user/password"
    );

    let old = ask().await;
    sqlx::query!("UPDATE account_links SET expires_at = now() - interval '1 minute'")
        .execute(&db)
        .await
        .unwrap();
    assert_eq!(
        visitor.get(&old).await.props()["link"]["url"],
        "/user/password"
    );
    assert_eq!(
        visitor.post(&old, form).await.props()["link"]["url"],
        "/user/password"
    );
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn a_reset_request_does_not_reveal_which_addresses_have_accounts(db: PgPool) {
    let (visitor, outbox) = Client::site_with_mail(&db).await;
    person(&db, "ada", "ada@example.com").await;
    let known = visitor
        .post("/user/password", json!({ "email": "ada@example.com" }))
        .await;
    assert_eq!(outbox.wait_for(1).await.len(), 1);
    let unknown = visitor
        .post("/user/password", json!({ "email": "nobody@example.com" }))
        .await;
    assert_eq!(
        outbox.settle().await.len(),
        1,
        "nothing is sent to strangers"
    );
    assert_eq!(known.status, unknown.status);
    assert_eq!(known.body, unknown.body);
    assert!(known.body.contains("If an account uses this address"));

    // Blocked accounts get nothing either, and look the same.
    person(&db, "bob", "bob@example.com").await;
    sqlx::query!("UPDATE users SET active = false WHERE name = 'bob'")
        .execute(&db)
        .await
        .unwrap();
    let blocked = visitor
        .post("/user/password", json!({ "email": "bob@example.com" }))
        .await;
    assert_eq!(blocked.body, known.body);
    assert_eq!(outbox.settle().await.len(), 1);
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn reset_requests_are_limited(db: PgPool) {
    let (visitor, outbox) = Client::site_with_mail(&db).await;
    person(&db, "ada", "ada@example.com").await;
    let ask = async || {
        visitor
            .post("/user/password", json!({ "email": "ada@example.com" }))
            .await
    };
    for _ in 0..5 {
        assert_eq!(ask().await.status, StatusCode::OK);
    }
    let refused = ask().await;
    assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(refused.props()["errors"]["email"].is_string());
    assert_eq!(outbox.wait_for(5).await.len(), 5);
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn registration_does_not_exist_while_it_is_closed(db: PgPool) {
    let (visitor, outbox) = Client::site_with_mail(&db).await;
    assert_eq!(
        visitor.get("/user/register").await.status,
        StatusCode::NOT_FOUND
    );
    let form = json!({ "name": "eve", "email": "eve@example.com", "password": PASSWORD });
    let reply = visitor.post("/user/register", form).await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    assert!(outbox.settle().await.is_empty());
    assert_eq!(
        visitor.get("/user/login").await.props()["canRegister"],
        false
    );
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn registering_needs_a_confirmed_email_address(db: PgPool) {
    let (visitor, outbox) = Client::site_with_mail(&db).await;
    set_registration(&db, "visitors").await;
    assert_eq!(
        visitor.get("/user/login").await.props()["canRegister"],
        true
    );
    assert_eq!(visitor.get("/user/register").await.status, StatusCode::OK);

    // There is no password to choose yet.
    let form = json!({ "name": "eve", "email": "eve@example.com" });
    assert_eq!(
        visitor.post("/user/register", form).await.status,
        StatusCode::OK
    );
    let login = json!({ "name": "eve", "password": PASSWORD });
    let before = visitor.post("/user/login", login.clone()).await;
    assert_eq!(
        before.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "not verified yet"
    );

    let path = link(&outbox, "eve@example.com").await;
    assert!(path.starts_with("/user/verify/"));
    let confirm = visitor.get(&path).await;
    assert_eq!(confirm.props()["button"], "Confirm my address");
    assert!(confirm.props()["message"].as_str().unwrap().contains("eve"));
    assert_eq!(
        visitor.post("/user/login", login.clone()).await.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "opening the link does nothing"
    );
    let confirmed = visitor.post(&path, json!({})).await;
    assert_eq!(confirmed.status, StatusCode::SEE_OTHER);
    assert_eq!(
        visitor.post("/user/login", login.clone()).await.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "no password yet"
    );
    // The link only works once.
    assert_eq!(
        visitor.post(&path, json!({})).await.props()["heading"],
        "This link does not work"
    );

    let choose = confirmed.location.unwrap();
    let short = visitor.post(&choose, json!({ "password": "short" })).await;
    assert_eq!(short.status, StatusCode::UNPROCESSABLE_ENTITY);
    let done = visitor.post(&choose, json!({ "password": PASSWORD })).await;
    assert_eq!(done.location.as_deref(), Some("/user/login?notice=welcome"));
    assert_eq!(
        visitor.post("/user/login", login).await.status,
        StatusCode::SEE_OTHER
    );
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn registration_can_wait_for_an_administrators_approval(db: PgPool) {
    let (visitor, outbox) = Client::site_with_mail(&db).await;
    set_registration(&db, "visitors_with_approval").await;
    let form = json!({ "name": "eve", "email": "eve@example.com" });
    visitor.post("/user/register", form).await;
    let login = json!({ "name": "eve", "password": PASSWORD });

    let done = confirm_and_choose(&visitor, &outbox, "eve@example.com", PASSWORD).await;
    assert_eq!(done.status, StatusCode::OK);
    assert_eq!(done.props()["heading"], "Thank you");
    let waiting = visitor.post("/user/login", login.clone()).await;
    assert_eq!(
        waiting.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "not approved yet"
    );
    // Only someone who knows the password is told why. A wrong password, and
    // a name that nobody has, get the same answer as always.
    assert_eq!(
        waiting.props()["errors"]["name"],
        "Your account is waiting for approval by an administrator."
    );
    for (name, password) in [("eve", "wrong password"), ("nobody", PASSWORD)] {
        let refused = visitor
            .post("/user/login", json!({ "name": name, "password": password }))
            .await;
        assert_eq!(
            refused.props()["errors"]["name"],
            "The name or password is incorrect.",
            "{name}"
        );
    }

    let admin = visitor.log_in("admin").await;
    let people = admin.get("/admin/people").await.props();
    let eve = people["users"]
        .as_array()
        .unwrap()
        .iter()
        .find(|user| user["name"] == "eve")
        .unwrap();
    assert_eq!(eve["awaitingApproval"], true);
    assert_eq!(eve["email"], "eve@example.com");
    let url = format!("/admin/people/{}", eve["id"]);
    admin.post(&url, json!({ "active": true })).await;
    assert_eq!(
        visitor.post("/user/login", login).await.status,
        StatusCode::SEE_OTHER
    );
    let people = admin.get("/admin/people").await.props();
    assert!(
        people["users"]
            .as_array()
            .unwrap()
            .iter()
            .all(|user| user["awaitingApproval"] == false)
    );
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn an_address_that_has_an_account_is_not_revealed_by_registering(db: PgPool) {
    let (visitor, outbox) = Client::site_with_mail(&db).await;
    set_registration(&db, "visitors").await;
    person(&db, "ada", "ada@example.com").await;
    let fresh = json!({ "name": "eve", "email": "eve@example.com" });
    let first = visitor.post("/user/register", fresh).await;
    let taken = json!({ "name": "bob", "email": "ADA@example.com" });
    let second = visitor.post("/user/register", taken).await;
    assert_eq!(first.status, second.status);
    assert_eq!(first.body, second.body);

    let names: Vec<_> = sqlx::query_scalar!("SELECT name FROM users ORDER BY name")
        .fetch_all(&db)
        .await
        .unwrap();
    assert_eq!(names, ["ada", "admin", "eve"]);
    // The owner is told, and nobody else gets a link.
    let messages = outbox.wait_for(2).await;
    assert_eq!(messages.len(), 2);
    let notice = messages
        .iter()
        .find(|message| message.to.eq_ignore_ascii_case("ada@example.com"))
        .unwrap();
    assert!(!notice.text.contains("/user/verify/"));
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn changing_the_password_needs_the_current_one_and_ends_other_sessions(db: PgPool) {
    let (visitor, outbox) = Client::site_with_mail(&db).await;
    person(&db, "ada", "ada@example.com").await;
    let here = visitor.log_in("ada").await;
    let elsewhere = visitor.log_in("ada").await;

    let wrong = here
        .post(
            "/user/account/password",
            json!({ "current": "wrong password", "new": "a new password" }),
        )
        .await;
    assert_eq!(wrong.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(wrong.props()["errors"]["current"].is_string());
    assert_eq!(elsewhere.get("/user/account").await.status, StatusCode::OK);
    assert!(outbox.settle().await.is_empty());

    let reply = here
        .post(
            "/user/account/password",
            json!({ "current": PASSWORD, "new": "a new password" }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER);
    assert_eq!(here.get("/user/account").await.status, StatusCode::OK);
    assert_eq!(
        elsewhere.get("/user/account").await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(outbox.wait_for(1).await[0].to, "ada@example.com");
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn people_log_in_with_their_email_address(db: PgPool) {
    let visitor = Client::site(&db).await;
    person(&db, "ada", "ada@example.com").await;
    let reply = visitor
        .post(
            "/user/login",
            json!({ "name": "Ada@Example.com", "password": PASSWORD }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER);
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn an_email_address_cannot_be_used_twice(db: PgPool) {
    let visitor = Client::site(&db).await;
    person(&db, "ada", "ada@example.com").await;
    person(&db, "bob", "bob@example.com").await;
    let admin = visitor.log_in("admin").await;
    let reply = admin
        .post(
            "/admin/people",
            json!({ "name": "cy", "email": "ada@example.com", "password": PASSWORD }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(reply.props()["errors"]["email"].is_string());
    let reply = admin
        .post(
            "/admin/people",
            json!({ "name": "cy", "email": "cy@example.com", "password": PASSWORD }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER);
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn profile_fields_are_edited_on_the_account_page(db: PgPool) {
    let visitor = Client::site(&db).await;
    person(&db, "ada", "ada@example.com").await;
    let admin = visitor.log_in("admin").await;
    let page = admin.get("/admin/people/settings").await.props();
    let original = page["settings"].clone();
    let changed = json!({ "registration": "admins_only", "fields": [
        { "name": "bio", "label": "About you", "field_type": "text", "required": true }
    ] });
    let reply = admin
        .post(
            "/admin/people/settings",
            json!({ "original": original, "changed": changed }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER);

    let ada = visitor.log_in("ada").await;
    assert_eq!(
        ada.get("/user/account").await.props()["profile"]["fields"][0]["name"],
        "bio"
    );
    let missing = ada
        .post("/user/account/profile", json!({ "fields": {} }))
        .await;
    assert_eq!(missing.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(missing.props()["errors"]["fields.bio"].is_string());

    let fields = json!({ "bio": [{ "type": "text", "value": "Hello" }] });
    let saved = ada
        .post("/user/account/profile", json!({ "fields": fields }))
        .await;
    assert_eq!(saved.status, StatusCode::SEE_OTHER);
    let account = ada.get("/user/account").await.props();
    assert_eq!(account["email"], "ada@example.com");
    assert_eq!(account["profile"]["values"], fields);
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn every_kind_of_profile_field_is_set_up_validated_and_shown(db: PgPool) {
    let visitor = Client::site(&db).await;
    person(&db, "ada", "ada@example.com").await;
    let admin = visitor.log_in("admin").await;
    let public = admin
        .post("/node/add/article", article("Public page", None))
        .await;
    assert_eq!(public.status, StatusCode::SEE_OTHER);
    let mut secret = article("Secret plans", None);
    secret["state"] = json!("draft");
    secret["alias"] = json!("/secret");
    assert_eq!(
        admin.post("/node/add/article", secret).await.status,
        StatusCode::SEE_OTHER
    );
    let id = |alias: &str| {
        let alias = alias.to_owned();
        let db = db.clone();
        async move {
            sqlx::query_scalar::<_, i64>("SELECT entity_id FROM path_alias WHERE alias = $1")
                .bind(alias)
                .fetch_one(&db)
                .await
                .unwrap()
        }
    };
    let (public, secret) = (id("/hello").await, id("/secret").await);

    let settings = admin.get("/admin/people/settings").await.props();
    let types: Vec<_> = settings["fieldTypes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|kind| kind["id"].as_str().unwrap().to_owned())
        .collect();
    for kind in [
        "date",
        "date_time",
        "link",
        "list",
        "email",
        "decimal",
        "content",
    ] {
        assert!(types.contains(&kind.to_owned()), "{kind}");
    }
    assert!(!types.contains(&"media".to_owned()) && !types.contains(&"term".to_owned()));
    assert_eq!(settings["contentTypes"][0]["id"], "article");

    let field = |name: &str, kind: &str, more: Value| {
        let mut field = json!({ "name": name, "label": name, "field_type": kind });
        field
            .as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        field
    };
    let changed = json!({ "registration": "admins_only", "fields": [
        field("born", "date", json!({})),
        field("seen", "date_time", json!({})),
        field("site", "link", json!({})),
        field("colour", "list", json!({ "options": [{ "key": "red", "label": "Red one" }] })),
        field("contact", "email", json!({})),
        field("height", "decimal", json!({})),
        field("pick", "content", json!({ "content_types": ["article"] })),
    ] });
    let reply = admin
        .post(
            "/admin/people/settings",
            json!({ "original": settings["settings"], "changed": changed }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER);

    let ada = visitor.log_in("ada").await;
    let form = ada.get("/user/account").await.props();
    let widgets: Vec<_> = form["profile"]["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|field| field["widget"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        widgets,
        [
            "DateInput",
            "DateTimeInput",
            "LinkInput",
            "Select",
            "EmailInput",
            "DecimalInput",
            "ContentSelect"
        ]
    );
    assert_eq!(
        form["profile"]["fields"][3]["choices"][0]["label"],
        "Red one"
    );
    assert_eq!(
        form["profile"]["fields"][6]["contentTypes"],
        json!(["article"])
    );

    let good = json!({
        "born": [{ "type": "date", "value": "1990-02-03" }],
        "seen": [{ "type": "date_time", "value": "2026-02-03T10:00:00Z" }],
        "site": [{ "type": "link", "value": { "url": "https://example.com", "title": "Me" } }],
        "colour": [{ "type": "text", "value": "red" }],
        "contact": [{ "type": "text", "value": "ada@example.org" }],
        "height": [{ "type": "float", "value": 1.7 }],
        "pick": [{ "type": "ref", "value": public }],
    });
    let reply = ada
        .post("/user/account/profile", json!({ "fields": good }))
        .await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER);
    let form = ada.get("/user/account").await.props();
    assert_eq!(form["profile"]["values"], good);
    assert_eq!(form["profile"]["content"][0]["title"], "Public page");

    // Each kind of value is checked as it is on content.
    let bad = json!({
        "born": [{ "type": "date", "value": "2026-02-30" }],
        "seen": [{ "type": "date_time", "value": "yesterday" }],
        "site": [{ "type": "link", "value": { "url": "javascript:alert(1)", "title": "" } }],
        "colour": [{ "type": "text", "value": "green" }],
        "contact": [{ "type": "text", "value": "not an address" }],
        "height": [{ "type": "text", "value": "tall" }],
        "pick": [{ "type": "ref", "value": secret }],
    });
    let reply = ada
        .post("/user/account/profile", json!({ "fields": bad }))
        .await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    let errors = reply.props()["errors"].clone();
    for name in [
        "born", "seen", "site", "colour", "contact", "height", "pick",
    ] {
        assert!(errors[format!("fields.{name}")].is_string(), "{name}");
    }
    // Nothing was saved, and the secret title was not sent.
    let after = ada.get("/user/account").await;
    assert_eq!(after.props()["profile"]["values"], good);
    assert!(!after.body.contains("Secret plans") && !reply.body.contains("Secret plans"));

    // A reference to content that its owner cannot view, such as one that an
    // administrator chose, is kept but its title is not shown.
    let hidden = json!({ "pick": [{ "type": "ref", "value": secret }] });
    sqlx::query("UPDATE users SET fields = $1 WHERE name = 'ada'")
        .bind(&hidden)
        .execute(&db)
        .await
        .unwrap();
    let shown = ada.get("/user/account").await;
    assert!(!shown.body.contains("Secret plans"));
    assert_eq!(shown.props()["profile"]["content"], json!([]));
    let again = ada
        .post("/user/account/profile", json!({ "fields": hidden }))
        .await;
    assert_eq!(again.status, StatusCode::SEE_OTHER);
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn links_in_email_use_the_site_address_and_not_the_host_header(db: PgPool) {
    let (visitor, outbox) = Client::site_with_mail(&db).await;
    person(&db, "ada", "ada@example.com").await;
    let request = Request::builder()
        .method(Method::POST)
        .uri("/user/password")
        .header("host", "evil.example")
        .header("x-forwarded-host", "evil.example")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({ "email": "ada@example.com" }).to_string(),
        ))
        .unwrap();
    visitor.send(request).await;
    let text = outbox.wait_for(1).await[0].text.clone();
    assert!(text.contains(&format!("{SITE_URL}/user/reset/")));
    assert!(!text.contains("evil.example"));
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn only_user_administrators_manage_accounts(db: PgPool) {
    let visitor = Client::site(&db).await;
    person(&db, "ada", "ada@example.com").await;
    sqlx::query!("UPDATE users SET active = false, signup = 'pending' WHERE name = 'ada'")
        .execute(&db)
        .await
        .unwrap();
    person(&db, "bob", "bob@example.com").await;
    let bob = visitor.log_in("bob").await;
    let settings = json!({ "registration": "visitors", "fields": [] });
    for client in [&visitor, &bob] {
        assert_eq!(
            client.get("/admin/people/settings").await.status,
            StatusCode::FORBIDDEN
        );
        let reply = client
            .post(
                "/admin/people/settings",
                json!({ "original": settings, "changed": settings }),
            )
            .await;
        assert_eq!(reply.status, StatusCode::FORBIDDEN);
        assert_eq!(
            client.get("/admin/people").await.status,
            StatusCode::FORBIDDEN
        );
        let ada = sqlx::query_scalar!("SELECT id FROM users WHERE name = 'ada'")
            .fetch_one(&db)
            .await
            .unwrap();
        let approve = client
            .post(&format!("/admin/people/{ada}"), json!({ "active": true }))
            .await;
        assert_eq!(approve.status, StatusCode::FORBIDDEN);
    }
    let waiting = sqlx::query_scalar!("SELECT active FROM users WHERE name = 'ada'")
        .fetch_one(&db)
        .await
        .unwrap();
    assert!(!waiting);
}

async fn change_email(client: &Client, email: &str, password: &str) -> Reply {
    client
        .post(
            "/user/account/email",
            json!({ "email": email, "password": password }),
        )
        .await
}

async fn email_of(db: &PgPool, name: &str) -> Option<String> {
    sqlx::query_scalar!("SELECT email FROM users WHERE name = $1", name)
        .fetch_one(db)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn an_email_address_changes_only_after_the_new_one_is_confirmed(db: PgPool) {
    let (visitor, outbox) = Client::site_with_mail(&db).await;
    person(&db, "ada", "ada@example.com").await;
    let ada = visitor.log_in("ada").await;

    let wrong = change_email(&ada, "new@example.com", "wrong password").await;
    assert_eq!(wrong.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(wrong.props()["errors"]["password"].is_string());
    let invalid = change_email(&ada, "not an address", PASSWORD).await;
    assert!(invalid.props()["errors"]["email"].is_string());
    assert!(outbox.settle().await.is_empty());

    let asked = change_email(&ada, "new@example.com", PASSWORD).await;
    assert_eq!(asked.status, StatusCode::OK);
    assert!(asked.props()["emailNotice"].is_string());
    assert_eq!(
        email_of(&db, "ada").await.as_deref(),
        Some("ada@example.com")
    );
    let path = link(&outbox, "new@example.com").await;
    assert!(path.starts_with("/user/email/"));

    // Opening the link changes nothing. The button does, once.
    assert_eq!(ada.get(&path).await.props()["button"], "Confirm my address");
    assert_eq!(
        email_of(&db, "ada").await.as_deref(),
        Some("ada@example.com")
    );
    let done = visitor.post(&path, json!({})).await;
    assert_eq!(done.props()["heading"], "Your email address is changed");
    assert_eq!(
        email_of(&db, "ada").await.as_deref(),
        Some("new@example.com")
    );
    let again = visitor.post(&path, json!({})).await;
    assert_eq!(again.props()["heading"], "This link does not work");

    // The old address is told.
    let messages = outbox.wait_for(2).await;
    assert_eq!(messages[1].to, "ada@example.com");
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn asking_for_a_taken_address_looks_the_same_as_a_free_one(db: PgPool) {
    let (visitor, outbox) = Client::site_with_mail(&db).await;
    person(&db, "ada", "ada@example.com").await;
    person(&db, "bob", "bob@example.com").await;
    let bob = visitor.log_in("bob").await;

    let free = change_email(&bob, "free@example.com", PASSWORD).await;
    let taken = change_email(&bob, "ADA@example.com", PASSWORD).await;
    assert_eq!(free.status, taken.status);
    assert_eq!(free.body, taken.body);

    let messages = outbox.wait_for(2).await;
    assert!(messages[0].text.contains("/user/email/"));
    assert!(messages[1].to.eq_ignore_ascii_case("ada@example.com"));
    assert!(!messages[1].text.contains("/user/email/"));
    assert_eq!(
        email_of(&db, "bob").await.as_deref(),
        Some("bob@example.com")
    );
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn an_address_taken_in_the_meantime_is_not_used(db: PgPool) {
    let (visitor, outbox) = Client::site_with_mail(&db).await;
    person(&db, "bob", "bob@example.com").await;
    let bob = visitor.log_in("bob").await;
    change_email(&bob, "free@example.com", PASSWORD).await;
    let path = link(&outbox, "free@example.com").await;
    person(&db, "ada", "free@example.com").await;
    let done = visitor.post(&path, json!({})).await;
    assert_eq!(done.props()["heading"], "This link does not work");
    assert_eq!(
        email_of(&db, "bob").await.as_deref(),
        Some("bob@example.com")
    );
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn the_first_to_register_an_address_cannot_use_the_account_of_its_owner(db: PgPool) {
    let (visitor, outbox) = Client::site_with_mail(&db).await;
    set_registration(&db, "visitors").await;
    // Mallory tries to leave a password of their own behind.
    let mallory = json!({
        "name": "mallory", "email": "vic@example.com", "password": "mallory password"
    });
    visitor.post("/user/register", mallory).await;
    let stale = link(&outbox, "vic@example.com").await;
    let owner = json!({ "name": "vic", "email": "vic@example.com" });
    visitor.post("/user/register", owner).await;
    outbox.wait_for(2).await;

    // The old link and the old account are gone.
    assert_eq!(
        visitor.post(&stale, json!({})).await.props()["heading"],
        "This link does not work"
    );
    let done = confirm_and_choose(&visitor, &outbox, "vic@example.com", "owner password").await;
    assert_eq!(done.status, StatusCode::SEE_OTHER);

    let login = |name: &str, password: &str| {
        let form = json!({ "name": name, "password": password });
        let visitor = &visitor;
        async move { visitor.post("/user/login", form).await.status }
    };
    assert_eq!(login("vic", "owner password").await, StatusCode::SEE_OTHER);
    assert_eq!(
        login("vic@example.com", "owner password").await,
        StatusCode::SEE_OTHER
    );
    for (name, password) in [
        ("vic", "mallory password"),
        ("vic@example.com", "mallory password"),
        ("mallory", "mallory password"),
        ("vic", PASSWORD),
    ] {
        assert_eq!(
            login(name, password).await,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{name}"
        );
    }
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn registering_looks_the_same_for_new_taken_and_unconfirmed_addresses(db: PgPool) {
    let (visitor, outbox) = Client::site_with_mail(&db).await;
    set_registration(&db, "visitors").await;
    person(&db, "ada", "ada@example.com").await;
    let register = async |name: &str, email: &str| {
        let form = json!({ "name": name, "email": email });
        visitor.post("/user/register", form).await
    };
    let fresh = register("eve", "eve@example.com").await;
    let unconfirmed = register("eve2", "EVE@example.com").await;
    let taken = register("bob", "ada@example.com").await;
    for other in [&unconfirmed, &taken] {
        assert_eq!(fresh.status, other.status);
        assert_eq!(fresh.body, other.body);
    }
    let messages = outbox.wait_for(3).await;
    assert_eq!(messages.len(), 3);
    assert_eq!(outbox.settle().await.len(), 3);
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn a_password_reset_deletes_access_tokens(db: PgPool) {
    let (visitor, outbox) = Client::site_with_mail(&db).await;
    person(&db, "ada", "ada@example.com").await;
    let ada = visitor.log_in("ada").await;
    ada.post(
        "/user/account/tokens",
        json!({ "name": "app", "read_only": true, "days": 30 }),
    )
    .await;
    let tokens = sqlx::query_scalar!(r#"SELECT count(*) AS "n!" FROM api_token"#)
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(tokens, 1);
    visitor
        .post("/user/password", json!({ "email": "ada@example.com" }))
        .await;
    let path = link(&outbox, "ada@example.com").await;
    assert!(outbox.wait_for(1).await[0].text.contains("access tokens"));
    visitor
        .post(&path, json!({ "password": "a new password" }))
        .await;
    let tokens = sqlx::query_scalar!(r#"SELECT count(*) AS "n!" FROM api_token"#)
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(tokens, 0);
}

/// Adds a field of every new type to articles.
async fn article_with_new_fields(admin: &Client) {
    let url = "/admin/types/article";
    let original = admin.get(url).await.props()["type"].take();
    let mut changed = original.clone();
    let field = |name: &str, field_type: &str, settings: Value| {
        let mut field = json!({
            "name": name, "label": name, "field_type": field_type,
            "required": false, "multiple": false, "vocabulary": null,
        });
        field
            .as_object_mut()
            .unwrap()
            .extend(settings.as_object().unwrap().clone());
        field
    };
    let size = json!({ "options": [
        { "key": "small", "label": "Small one" }, { "key": "large", "label": "Large one" },
    ] });
    for new in [
        field("day", "date", json!({})),
        field("start", "date_time", json!({})),
        field("website", "link", json!({})),
        field("size", "list", size),
        field("contact", "email", json!({})),
        field("price", "decimal", json!({})),
        field("related", "content", json!({ "multiple": true })),
    ] {
        changed["fields"].as_array_mut().unwrap().push(new);
    }
    let reply = admin
        .post(url, json!({ "original": original, "changed": changed }))
        .await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER, "{}", reply.body);
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn content_with_every_new_field_type_is_made_through_the_form(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    article_with_new_fields(&admin).await;
    let other = admin
        .post("/node/add/article", article("Other", None))
        .await;
    assert_eq!(other.status, StatusCode::SEE_OTHER);
    let other = visitor.get("/hello").await.props()["node"]["id"].clone();

    let mut node = article("Meetup", None);
    node["alias"] = json!("/meetup");
    node["fields"] = json!({
        "day": [{ "type": "date", "value": "2026-12-04" }],
        "start": [{ "type": "date_time", "value": "2026-12-04T10:30:00Z" }],
        "website": [{ "type": "link", "value": { "url": "https://example.com", "title": "Docs" } }],
        "size": [{ "type": "text", "value": "large" }],
        "contact": [{ "type": "text", "value": "hi@example.com" }],
        "price": [{ "type": "float", "value": 9.5 }],
        "related": [{ "type": "ref", "value": other }],
    });
    let reply = admin.post("/node/add/article", node.clone()).await;
    assert_eq!(reply.location.as_deref(), Some("/meetup"), "{}", reply.body);

    let page = visitor.get("/meetup").await.props();
    let shown = |name: &str| {
        let field = page["fields"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["label"] == name);
        field.unwrap().clone()
    };
    assert_eq!(shown("day")["formatter"], "Date");
    assert_eq!(shown("day")["values"][0]["value"], "2026-12-04");
    assert_eq!(shown("start")["values"][0]["value"], "2026-12-04T10:30:00Z");
    assert_eq!(
        shown("website")["values"][0]["value"]["url"],
        "https://example.com"
    );
    // The list shows the label of the option.
    assert_eq!(shown("size")["values"][0]["value"], "Large one");
    assert_eq!(shown("contact")["formatter"], "Email");
    assert_eq!(shown("price")["values"][0]["value"], 9.5);
    assert_eq!(shown("related")["nodes"][0]["url"], "/hello");

    // The form offers the options, and the title of what is referred to.
    let id = &page["node"]["id"];
    let form = admin.get(&format!("/node/{id}/edit")).await.props();
    let fields = form["type"]["fields"].as_array().unwrap();
    let size = fields.iter().find(|field| field["name"] == "size").unwrap();
    assert_eq!(size["widget"], "Select");
    assert_eq!(size["choices"][1]["label"], "Large one");
    assert_eq!(form["content"][0]["title"], "Other");
    assert_eq!(form["node"]["fields"], node["fields"]);

    // Mistakes are shown next to the field.
    for (name, value) in [
        ("day", json!({ "type": "date", "value": "2026-02-30" })),
        (
            "website",
            json!({ "type": "link", "value": { "url": "javascript:alert(1)", "title": "" } }),
        ),
        ("size", json!({ "type": "text", "value": "huge" })),
        ("contact", json!({ "type": "text", "value": "nobody" })),
        ("related", json!({ "type": "ref", "value": 987_654 })),
    ] {
        let mut wrong = node.clone();
        wrong["alias"] = json!("/wrong");
        wrong["fields"][name] = json!([value]);
        let reply = admin.post("/node/add/article", wrong).await;
        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY, "{name}");
        assert!(
            reply.props()["errors"][format!("fields.{name}")].is_string(),
            "{name}"
        );
    }
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn references_to_unpublished_content_are_not_shown_to_visitors(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    article_with_new_fields(&admin).await;
    let mut secret = article("Secret", None);
    secret["state"] = json!("draft");
    secret["alias"] = json!("/secret");
    let reply = admin.post("/node/add/article", secret).await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER);
    let secret = admin.get("/secret").await.props()["node"]["id"].clone();

    let mut node = article("Meetup", None);
    node["fields"] = json!({ "related": [{ "type": "ref", "value": secret }] });
    admin.post("/node/add/article", node).await;
    let related = |page: Value| page["fields"][0]["nodes"].clone();
    let page = admin.get("/hello").await.props();
    assert_eq!(related(page.clone())[0]["title"], "Secret");
    // Pages never get the IDs of referenced content, only what is shown.
    assert_eq!(page["fields"][0]["values"], json!([]));
    // The visitor sees the page, but not the title or the link.
    let page = visitor.get("/hello").await.props();
    assert_eq!(related(page.clone()), json!([]));
    assert!(!page.to_string().contains("Secret"));

    // The cached page changes when the referenced content is published.
    let url = format!("/node/{secret}/edit");
    let form = admin.get(&url).await.props();
    let mut published = article("Secret", form["node"]["revision"].as_i64());
    published["alias"] = json!("/secret");
    admin.post(&url, published).await;
    let page = visitor.get("/hello").await.props();
    assert_eq!(related(page)[0]["title"], "Secret");
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn the_content_picker_can_be_limited_to_content_types(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    admin
        .post("/node/add/article", article("Alpha", None))
        .await;
    let titles = |reply: Reply| -> Vec<String> {
        let found: Value = serde_json::from_str(&reply.body).unwrap();
        found
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["title"].as_str().unwrap().to_owned())
            .collect()
    };
    let plain = |url: &str| {
        let request = Request::get(url).body(Body::empty()).unwrap();
        admin.send(request)
    };
    assert_eq!(
        titles(plain("/admin/content-search?text=alpha").await),
        ["Alpha"]
    );
    let found = plain("/admin/content-search?text=alpha&types=article,page").await;
    assert_eq!(titles(found), ["Alpha"]);
    let found = plain("/admin/content-search?text=alpha&types=page").await;
    assert!(titles(found).is_empty());
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn reports_need_the_permission_to_view_them(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    admin
        .post("/admin/roles", json!({ "id": "staff", "label": "Staff" }))
        .await;
    let staff = drust_auth::RoleId::new("staff").unwrap();
    User::create(&db, "worker", PASSWORD, &[staff])
        .await
        .unwrap();
    let worker = visitor.log_in("worker").await;
    sqlx::query!(
        "INSERT INTO jobs (kind, payload, attempts, max_attempts) VALUES ('x', '{}', 5, 5)"
    )
    .execute(&db)
    .await
    .unwrap();
    let job = sqlx::query_scalar!("SELECT id FROM jobs")
        .fetch_one(&db)
        .await
        .unwrap();

    let pages = ["/admin/reports/logs", "/admin/reports/status"];
    let actions = [
        format!("/admin/reports/jobs/{job}/retry"),
        format!("/admin/reports/jobs/{job}/delete"),
    ];
    for who in [&visitor, &worker] {
        for page in pages {
            assert_eq!(who.get(page).await.status, StatusCode::FORBIDDEN, "{page}");
        }
        for action in &actions {
            let reply = who.post(action, json!({})).await;
            assert_eq!(reply.status, StatusCode::FORBIDDEN, "{action}");
        }
    }
    for page in pages {
        assert_eq!(admin.get(page).await.status, StatusCode::OK, "{page}");
    }

    let grant = json!({ "role": "staff", "permission": "view site reports", "granted": true });
    admin.post("/admin/permissions", grant).await;
    assert_eq!(
        worker.get("/admin/reports/logs").await.status,
        StatusCode::OK
    );
    assert_eq!(
        link_labels(&worker.get("/").await.props()),
        ["Status", "Log"]
    );
}

/// The labels in the administration bar.
fn link_labels(props: &Value) -> Vec<String> {
    let links = props["user"]["adminLinks"].as_array().unwrap();
    links
        .iter()
        .map(|link| link["label"].as_str().unwrap().to_owned())
        .collect()
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn the_permissions_page_groups_permissions_by_the_module_that_defines_them(db: PgPool) {
    let admin = Client::site(&db).await.log_in("admin").await;
    let props = admin.get("/admin/permissions").await.props();
    let permissions = props["permissions"].as_array().unwrap();
    let module_of = |id: &str| {
        permissions
            .iter()
            .find(|permission| permission["id"] == id)
            .map(|permission| permission["module"].as_str().unwrap().to_owned())
            .unwrap()
    };
    assert_eq!(module_of("administer users"), "People and permissions");
    assert_eq!(module_of("administer views"), "Views");
    assert_eq!(
        module_of("edit any article content"),
        module_of("administer content types")
    );
    // Each module's permissions come together, so the page shows each group once.
    let mut seen: Vec<&str> = permissions
        .iter()
        .map(|permission| permission["module"].as_str().unwrap())
        .collect();
    seen.dedup();
    let mut unique = seen.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(seen.len(), unique.len(), "{seen:?}");
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn administration_links_come_from_the_modules_and_respect_permissions(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    assert_eq!(visitor.get("/").await.props()["user"], Value::Null);

    let props = admin.get("/").await.props();
    let all = link_labels(&props);
    // In groups, in the sidebar's order, and by weight within a group.
    assert_eq!(
        all,
        [
            "Content",
            "Media",
            "Content types",
            "Workflows",
            "Taxonomy",
            "Views",
            "Menus",
            "Blocks",
            "People",
            "Permissions",
            "Image styles",
            "Redirects",
            "Settings",
            "Webhooks",
            "Status",
            "Log",
        ]
    );
    let groups: Vec<&str> = props["user"]["adminLinks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|link| link["group"].as_str().unwrap())
        .collect();
    assert_eq!(groups[..2], ["Content", "Content"]);
    assert_eq!(groups[8], "People");
    assert_eq!(groups[13], "Configuration");
    assert_eq!(groups[15], "Reports");
    assert_eq!(
        props["user"]["adminLinks"][4],
        json!({ "label": "Taxonomy", "url": "/admin/taxonomy", "group": "Structure" })
    );

    admin
        .post("/admin/roles", json!({ "id": "editor", "label": "Editor" }))
        .await;
    let role = drust_auth::RoleId::new("editor").unwrap();
    User::create(&db, "ed", PASSWORD, &[role]).await.unwrap();
    let ed = visitor.log_in("ed").await;
    // Nothing to do with content, so no empty list of it to open.
    assert!(link_labels(&ed.get("/").await.props()).is_empty());
    for permission in [
        "edit any article content",
        "administer views",
        "administer site",
        "create media",
    ] {
        let grant = json!({ "role": "editor", "permission": permission, "granted": true });
        admin.post("/admin/permissions", grant).await;
    }
    assert_eq!(
        link_labels(&ed.get("/").await.props()),
        ["Content", "Media", "Views", "Settings"]
    );
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn the_status_page_lists_checks_and_failed_jobs_can_be_retried_or_deleted(db: PgPool) {
    let admin = Client::site(&db).await.log_in("admin").await;
    for _ in 0..2 {
        sqlx::query!(
            "INSERT INTO jobs (kind, payload, attempts, max_attempts, last_error)
            VALUES ('mail', '{}', 5, 5, 'no server')"
        )
        .execute(&db)
        .await
        .unwrap();
    }
    let props = admin.get("/admin/reports/status").await.props();
    let titles: Vec<_> = props["checks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|check| check["title"].as_str().unwrap())
        .collect();
    for expected in ["Database", "Database updates", "Background jobs", "Uploads"] {
        assert!(titles.contains(&expected), "{titles:?}");
    }
    assert_eq!(props["failedJobs"].as_array().unwrap().len(), 2);
    let jobs = sqlx::query_scalar!("SELECT id FROM jobs ORDER BY id")
        .fetch_all(&db)
        .await
        .unwrap();

    let retry = admin
        .post(&format!("/admin/reports/jobs/{}/retry", jobs[0]), json!({}))
        .await;
    assert_eq!(retry.status, StatusCode::SEE_OTHER);
    let delete = admin
        .post(
            &format!("/admin/reports/jobs/{}/delete", jobs[1]),
            json!({}),
        )
        .await;
    assert_eq!(delete.status, StatusCode::SEE_OTHER);
    let props = admin.get("/admin/reports/status").await.props();
    assert_eq!(props["failedJobs"].as_array().unwrap().len(), 0);
    let missing = admin
        .post(
            &format!("/admin/reports/jobs/{}/delete", jobs[1]),
            json!({}),
        )
        .await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn the_log_page_filters_and_searches(db: PgPool) {
    let admin = Client::site(&db).await.log_in("admin").await;
    sqlx::query!(
        "INSERT INTO log_entries (level, target, message) VALUES
        ('WARN', 't', 'disk is slow'), ('ERROR', 't', 'disk is full'), ('INFO', 'audit', 'logged in')"
    )
    .execute(&db)
    .await
    .unwrap();
    let count = |reply: Reply| reply.props()["entries"].as_array().unwrap().len();
    assert_eq!(count(admin.get("/admin/reports/logs").await), 3);
    assert_eq!(count(admin.get("/admin/reports/logs?level=error").await), 1);
    assert_eq!(count(admin.get("/admin/reports/logs?search=DISK").await), 2);
    assert_eq!(
        count(
            admin
                .get("/admin/reports/logs?level=warn&search=full")
                .await
        ),
        0
    );
}

/// Runs `action` while the log layer is installed, then returns what was logged.
async fn logged_while(
    db: &PgPool,
    action: impl std::future::Future<Output = ()>,
) -> Vec<drust_system::LogEntry> {
    use tracing_subscriber::layer::SubscriberExt;
    // Tracing remembers for each place that logs whether anyone listens. Another
    // test's thread, which has no listener of its own, could make it remember
    // "nobody" before this test's listener exists. A global listener that takes
    // everything and does nothing keeps that from happening.
    static GLOBAL: std::sync::Once = std::sync::Once::new();
    GLOBAL.call_once(|| {
        drop(tracing::subscriber::set_global_default(
            tracing_subscriber::registry(),
        ));
    });
    let (layer, writer) = drust_system::log_layer();
    let (stop, stopped) = tokio::sync::watch::channel(false);
    let _guard = tracing::subscriber::set_default(tracing_subscriber::registry().with(layer));
    action.await;
    drop(_guard);
    let writer = tokio::spawn(writer.run(db.clone(), stopped));
    stop.send_replace(true);
    writer.await.unwrap();
    let filter = drust_system::LogFilter {
        page: 1,
        ..Default::default()
    };
    // Other tests running at the same time may log warnings too.
    let entries = drust_system::log_entries(db, &filter).await.unwrap().0;
    entries
        .into_iter()
        .filter(|entry| entry.target == "audit")
        .collect()
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn creating_a_role_and_logging_in_are_audited(db: PgPool) {
    let visitor = Client::site(&db).await;
    let entries = logged_while(&db, async {
        let admin = visitor.log_in("admin").await;
        admin
            .post("/admin/roles", json!({ "id": "staff", "label": "Staff" }))
            .await;
        // A name that already exists fails, and must not be reported as created.
        admin
            .post("/admin/roles", json!({ "id": "staff", "label": "Staff" }))
            .await;
        // Changing someone's address is audited, without the address.
        person(&db, "ada", "ada@example.com").await;
        let ada = sqlx::query_scalar!("SELECT id FROM users WHERE name = 'ada'")
            .fetch_one(&db)
            .await
            .unwrap();
        admin
            .post(
                &format!("/admin/people/{ada}"),
                json!({ "email": "new-address@example.com" }),
            )
            .await;
    })
    .await;
    let messages: Vec<_> = entries.iter().map(|entry| entry.message.as_str()).collect();
    assert_eq!(messages.iter().filter(|m| **m == "role created").count(), 1);
    let changed: Vec<_> = entries
        .iter()
        .filter(|entry| entry.message == "email address changed by an administrator")
        .collect();
    assert_eq!(changed.len(), 1, "{messages:?}");
    assert_eq!(changed[0].fields["user"], "admin");
    assert!(
        entries
            .iter()
            .all(|entry| !entry.fields.to_string().contains("example.com"))
    );
    assert!(messages.contains(&"logged in"), "{messages:?}");
    assert!(entries.iter().all(|entry| entry.target == "audit"));
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn a_very_long_login_name_is_stored_cut_short(db: PgPool) {
    let visitor = Client::site(&db).await;
    let name = "x".repeat(100_000);
    let entries = logged_while(&db, async {
        visitor
            .post("/user/login", json!({ "name": name, "password": "wrong" }))
            .await;
    })
    .await;
    assert_eq!(entries.len(), 1);
    let stored = entries[0].fields["user"].as_str().unwrap();
    assert_eq!(stored.len(), 100);
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn restoring_a_version_brings_back_references_the_editor_cannot_view(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    article_with_new_fields(&admin).await;
    // A page, which editors of articles cannot view while it is unpublished.
    let secret = json!({ "title": "Secret", "state": "draft", "alias": "/secret", "fields": {} });
    let reply = admin.post("/node/add/page", secret).await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER, "{}", reply.body);
    let secret = admin.get("/secret").await.props()["node"]["id"].clone();

    // The event links to the unpublished page, and later the link is removed.
    let mut meetup = article("Meetup", None);
    meetup["alias"] = json!("/meetup");
    admin.post("/node/add/article", meetup.clone()).await;
    let id = admin.get("/meetup").await.props()["node"]["id"].to_string();
    let edit = format!("/node/{id}/edit");
    let revision = admin.get(&edit).await.props()["node"]["revision"].as_i64();
    meetup["revision"] = json!(revision);
    meetup["fields"] = json!({ "related": [{ "type": "ref", "value": secret }] });
    assert_eq!(
        admin.post(&edit, meetup.clone()).await.status,
        StatusCode::SEE_OTHER
    );
    let history = format!("/node/{id}/history");
    let linked = admin.get(&history).await.props()["revisions"][0]["id"].clone();
    meetup["revision"] = admin.get(&edit).await.props()["node"]["revision"].clone();
    meetup["fields"] = json!({});
    assert_eq!(
        admin.post(&edit, meetup).await.status,
        StatusCode::SEE_OTHER
    );

    // An editor who cannot view unpublished content restores the first version.
    admin
        .post("/admin/roles", json!({ "id": "writer", "label": "Writer" }))
        .await;
    for permission in [
        "edit any article content",
        "view all revisions",
        "revert all revisions",
    ] {
        let grant = json!({ "role": "writer", "permission": permission, "granted": true });
        admin.post("/admin/permissions", grant).await;
    }
    let writer = drust_auth::RoleId::new("writer").unwrap();
    User::create(&db, "ada", PASSWORD, &[writer]).await.unwrap();
    let ada = visitor.log_in("ada").await;
    let seen = ada.get("/secret").await;
    assert_eq!(seen.status, StatusCode::FORBIDDEN, "{}", seen.body);
    let restored = ada
        .post(&format!("{history}/{linked}/restore"), json!({}))
        .await;
    assert_eq!(restored.status, StatusCode::SEE_OTHER, "{}", restored.body);
    let form = admin.get(&edit).await.props();
    assert_eq!(form["node"]["fields"]["related"][0]["value"], secret);
}

fn legal_workflow() -> Value {
    json!({
        "id": "legal", "label": "Legal", "initial": "draft",
        "states": [
            { "id": "draft", "label": "Draft", "published": false, "live": false },
            { "id": "legal_review", "label": "Legal review", "published": false, "live": false },
            { "id": "published", "label": "Published", "published": true, "live": true },
        ],
        "transitions": [
            { "id": "create_draft", "label": "Save as draft",
              "from": ["draft", "legal_review", "published"], "to": "draft" },
            { "id": "check", "label": "Send to legal", "from": ["draft"], "to": "legal_review" },
            { "id": "approve", "label": "Approve", "from": ["legal_review"], "to": "published" },
        ],
    })
}

/// Makes articles use the legal workflow.
async fn use_legal_workflow(admin: &Client) {
    assert_eq!(
        admin
            .post("/admin/workflows", legal_workflow())
            .await
            .status,
        StatusCode::SEE_OTHER
    );
    let url = "/admin/types/article";
    let original = admin.get(url).await.props()["type"].take();
    let mut changed = original.clone();
    changed["workflow"] = json!("legal");
    admin
        .post(url, json!({ "original": original, "changed": changed }))
        .await;
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn workflows_are_managed_by_those_who_may(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    User::create(&db, "member", PASSWORD, &[]).await.unwrap();
    let member = visitor.log_in("member").await;
    for client in [&visitor, &member] {
        assert_eq!(
            client.get("/admin/workflows").await.status,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            client
                .post("/admin/workflows", legal_workflow())
                .await
                .status,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            client
                .post("/admin/workflows/editorial/delete", json!({}))
                .await
                .status,
            StatusCode::FORBIDDEN
        );
    }

    let list = admin.get("/admin/workflows").await.props();
    assert_eq!(list["workflows"][0]["workflow"]["id"], "editorial");
    let broken =
        json!({ "id": "x", "label": "", "initial": "none", "states": [], "transitions": [] });
    let refused = admin.post("/admin/workflows", broken).await;
    assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(refused.props()["errors"]["label"].is_string());

    use_legal_workflow(&admin).await;
    let page = admin.get("/admin/workflows/legal").await.props();
    assert_eq!(page["workflow"]["states"][1]["id"], "legal_review");
    // The content type form offers the workflows.
    let types = admin.get("/admin/types").await.props();
    assert_eq!(types["workflows"].as_array().unwrap().len(), 2);

    // A workflow that a content type uses stays.
    let refused = admin.post("/admin/workflows/legal/delete", json!({})).await;
    assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        refused.props()["errors"]["legal.form"]
            .as_str()
            .unwrap()
            .contains("article")
    );

    // Changes are compared with what was opened.
    let original = page["workflow"].clone();
    let mut changed = original.clone();
    changed["label"] = json!("Legal checks");
    let change = json!({ "original": original, "changed": changed });
    let url = "/admin/workflows/legal";
    assert_eq!(
        admin.post(url, change.clone()).await.status,
        StatusCode::SEE_OTHER
    );
    assert_eq!(
        admin.post(url, change).await.status,
        StatusCode::UNPROCESSABLE_ENTITY
    );
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn a_state_that_content_is_in_cannot_be_removed(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    use_legal_workflow(&admin).await;
    let mut draft = article("Terms", None);
    draft["state"] = json!("draft");
    admin.post("/node/add/article", draft).await;
    let mut review = article("Terms", None);
    review["alias"] = json!("/terms");
    review["state"] = json!("legal_review");
    admin.post("/node/add/article", review).await;

    let original = admin.get("/admin/workflows/legal").await.props()["workflow"].take();
    let mut changed = original.clone();
    changed["states"].as_array_mut().unwrap().remove(1);
    changed["transitions"] = json!([
        { "id": "create_draft", "label": "Save as draft", "from": ["draft", "published"], "to": "draft" },
        { "id": "publish", "label": "Publish", "from": ["draft"], "to": "published" },
    ]);
    let reply = admin
        .post(
            "/admin/workflows/legal",
            json!({ "original": original, "changed": changed }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    let message = reply.props()["errors"]["states"].take();
    assert!(
        message.as_str().unwrap().starts_with("1 version uses"),
        "{message}"
    );
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn people_use_the_transitions_they_have_permission_for(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    use_legal_workflow(&admin).await;
    admin
        .post("/admin/roles", json!({ "id": "writer", "label": "Writer" }))
        .await;
    let permissions = [
        "create article content",
        "edit any article content",
        "use legal transition create_draft",
        "use legal transition check",
    ];
    for permission in permissions {
        let grant = json!({ "role": "writer", "permission": permission, "granted": true });
        assert_eq!(
            admin.post("/admin/permissions", grant).await.status,
            StatusCode::SEE_OTHER
        );
    }
    let writer = drust_auth::RoleId::new("writer").unwrap();
    User::create(&db, "ada", PASSWORD, &[writer]).await.unwrap();
    let ada = visitor.log_in("ada").await;

    // A new article starts as a draft, and can be sent to legal, not approved.
    let form = ada.get("/node/add/article").await.props();
    assert_eq!(form["node"]["state"], "draft");
    let labels: Vec<_> = form["states"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["label"].clone())
        .collect();
    assert_eq!(labels, [json!("Save as draft"), json!("Send to legal")]);
    let mut node = article("Terms", None);
    node["state"] = json!("published");
    assert_eq!(
        ada.post("/node/add/article", node.clone()).await.status,
        StatusCode::FORBIDDEN
    );
    node["state"] = json!("legal_review");
    assert_eq!(
        ada.post("/node/add/article", node).await.status,
        StatusCode::SEE_OTHER
    );

    // Approving is for someone else.
    let page = admin.get("/hello").await.props();
    assert_eq!(page["moderation"]["stateLabel"], "Legal review");
    let id = &page["node"]["id"];
    let approve = json!({ "state": "published", "revision": page["moderation"]["revision"] });
    let url = format!("/node/{id}/state");
    assert_eq!(
        ada.post(&url, approve.clone()).await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        admin.post(&url, approve).await.status,
        StatusCode::SEE_OTHER
    );
    assert_eq!(visitor.get("/hello").await.status, StatusCode::OK);

    // The list of content can be limited to a state.
    let list = admin.get("/admin/content?state=legal_review").await.props();
    assert_eq!(list["nodes"], json!([]));
    let states = list["states"].as_array().unwrap();
    assert!(states.iter().any(|state| state["label"] == "Legal review"));
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn workflow_changes_are_audited(db: PgPool) {
    let visitor = Client::site(&db).await;
    let entries = logged_while(&db, async {
        let admin = visitor.log_in("admin").await;
        use_legal_workflow(&admin).await;
        admin.post("/admin/workflows", legal_workflow()).await;
        let url = "/admin/types/article";
        let original = admin.get(url).await.props()["type"].take();
        let mut changed = original.clone();
        changed["workflow"] = Value::Null;
        admin
            .post(url, json!({ "original": original, "changed": changed }))
            .await;
        admin.post("/admin/workflows/legal/delete", json!({})).await;
    })
    .await;
    let messages: Vec<_> = entries.iter().map(|entry| entry.message.as_str()).collect();
    assert_eq!(
        messages
            .iter()
            .filter(|m| **m == "workflow created")
            .count(),
        1
    );
    assert_eq!(
        messages
            .iter()
            .filter(|m| **m == "workflow deleted")
            .count(),
        1
    );
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn views_show_tables_with_content_that_visitors_may_see(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    article_with_new_fields(&admin).await;
    let hall = json!({ "title": "Hall", "state": "published", "alias": "/hall", "fields": {} });
    assert_eq!(
        admin.post("/node/add/page", hall).await.status,
        StatusCode::SEE_OTHER
    );
    let hall_id = admin.get("/hall").await.props()["node"]["id"].clone();
    let mut meetup = article("Meetup", None);
    meetup["alias"] = json!("/meetup");
    meetup["fields"] = json!({
        "related": [{ "type": "ref", "value": hall_id }],
        "day": [{ "type": "date", "value": "2026-12-04" }],
    });
    admin.post("/node/add/article", meetup).await;

    let columns = json!([
        { "kind": "title" },
        { "kind": "field", "name": "day" },
        { "kind": "referenced", "via": "related", "field": "title" },
    ]);
    let mut view = json!({
        "id": "meetups", "label": "Meetups", "path": "/meetups", "permission": null,
        "content_type": "article", "filters": [],
        "sort": { "by": "title", "descending": false }, "page_size": 10,
        "display": { "type": "table", "columns": columns },
        "group_by": { "kind": "type" },
    });
    let preview = admin.post("/admin/view-preview", view.clone()).await;
    let preview: Value = serde_json::from_str(&preview.body).unwrap();
    assert_eq!(preview["rows"][0]["cells"][1]["value"], "2026-12-04");
    let reply = admin
        .post(
            "/admin/views",
            json!({ "original": null, "changed": view.clone() }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER, "{}", reply.body);

    let hall_cell = |page: &Value| page["rows"][0]["cells"][2].clone();
    let page = visitor.get("/meetups").await.props();
    assert_eq!(page["display"]["type"], "table");
    assert_eq!(page["rows"][0]["group"]["text"], "Article");
    assert_eq!(hall_cell(&page)["text"], "Hall");

    // Changing the referenced content changes the cached page.
    let edit = format!("/node/{hall_id}/edit");
    let revision = admin.get(&edit).await.props()["node"]["revision"].clone();
    let renamed = json!({
        "title": "Big hall", "state": "published", "alias": "/hall", "fields": {},
        "revision": revision,
    });
    admin.post(&edit, renamed.clone()).await;
    let page = visitor.get("/meetups").await.props();
    assert_eq!(hall_cell(&page)["text"], "Big hall");

    // Visitors cannot see what is not published.
    let revision = admin.get(&edit).await.props()["node"]["revision"].clone();
    let mut hidden = renamed;
    hidden["state"] = json!("draft");
    hidden["revision"] = revision;
    admin.post(&edit, hidden).await;
    let page = visitor.get("/meetups").await.props();
    assert_eq!(hall_cell(&page)["kind"], "empty");
    assert_eq!(
        hall_cell(&admin.get("/meetups").await.props())["text"],
        "Big hall"
    );

    // A column that does not exist is refused, with a message by column.
    view["display"]["columns"][1] = json!({ "kind": "field", "name": "nothing" });
    let reply = admin.post("/admin/view-preview", view).await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    let errors: Value = serde_json::from_str(&reply.body).unwrap();
    assert_eq!(
        errors["errors"]["columns.1"],
        "Choose a field of the content type."
    );
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn a_reset_cancels_an_email_change_that_an_attacker_started(db: PgPool) {
    let (visitor, outbox) = Client::site_with_mail(&db).await;
    person(&db, "ada", "ada@example.com").await;
    let attacker = visitor.log_in("ada").await;
    change_email(&attacker, "thief@example.com", PASSWORD).await;
    let pending = link(&outbox, "thief@example.com").await;

    // The owner notices and resets the password.
    visitor
        .post("/user/password", json!({ "email": "ada@example.com" }))
        .await;
    let reset = link(&outbox, "ada@example.com").await;
    visitor
        .post(&reset, json!({ "password": "a new password" }))
        .await;

    let late = visitor.post(&pending, json!({})).await;
    assert_eq!(late.props()["heading"], "This link does not work");
    assert_eq!(
        email_of(&db, "ada").await.as_deref(),
        Some("ada@example.com")
    );
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn old_unconfirmed_accounts_and_links_are_deleted_by_a_scheduled_task(db: PgPool) {
    set_registration(&db, "visitors").await;
    person(&db, "ada", "ada@example.com").await;
    for (name, days) in [("old", 8), ("recent", 6)] {
        sqlx::query!(
            "INSERT INTO users (name, email, password_hash, active, signup, created_at)
            VALUES ($1, $1 || '@example.com', 'x', false, 'unverified', now() - $2 * interval '1 day')",
            name,
            f64::from(days)
        )
        .execute(&db)
        .await
        .unwrap();
    }
    // An old account that was confirmed stays, and so does a link that is valid.
    sqlx::query!("UPDATE users SET created_at = now() - interval '30 days' WHERE name = 'ada'")
        .execute(&db)
        .await
        .unwrap();
    let ada = sqlx::query_scalar!("SELECT id FROM users WHERE name = 'ada'")
        .fetch_one(&db)
        .await
        .unwrap();
    sqlx::query!(
        "INSERT INTO account_links (token_hash, user_id, purpose, expires_at) VALUES
        ('\\x01', $1, 'reset', now() - interval '1 minute'),
        ('\\x02', $1, 'reset', now() + interval '1 hour')",
        ada
    )
    .execute(&db)
    .await
    .unwrap();

    let mut system = drust_system::System::new(db.clone());
    let modules = drust_web::modules(&db, Arc::new(InMemory::new())).unwrap();
    for task in modules.scheduled_tasks() {
        system.add_task(task);
    }
    system.tick().await.unwrap();

    let names: Vec<_> = sqlx::query_scalar!("SELECT name FROM users ORDER BY name")
        .fetch_all(&db)
        .await
        .unwrap();
    assert_eq!(names, ["ada", "recent"]);
    let links = sqlx::query_scalar!(r#"SELECT count(*) AS "n!" FROM account_links"#)
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(links, 1);
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn confirming_a_new_address_is_audited_with_the_account_name(db: PgPool) {
    let (visitor, outbox) = Client::site_with_mail(&db).await;
    person(&db, "ada", "ada@example.com").await;
    let entries = logged_while(&db, async {
        let ada = visitor.log_in("ada").await;
        change_email(&ada, "new@example.com", PASSWORD).await;
        let path = link(&outbox, "new@example.com").await;
        visitor.post(&path, json!({})).await;
    })
    .await;
    let changed: Vec<_> = entries
        .iter()
        .filter(|entry| entry.message == "email address changed")
        .collect();
    assert_eq!(changed.len(), 1);
    assert_eq!(changed[0].fields["user"], "ada");
    assert!(
        entries
            .iter()
            .all(|entry| !entry.fields.to_string().contains("example.com"))
    );
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn roles_cannot_be_given_to_an_unconfirmed_account(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    sqlx::query!(
        "INSERT INTO users (name, email, password_hash, active, signup)
        VALUES ('eve', 'eve@example.com', 'x', false, 'unverified')"
    )
    .execute(&db)
    .await
    .unwrap();
    let eve = sqlx::query_scalar!("SELECT id FROM users WHERE name = 'eve'")
        .fetch_one(&db)
        .await
        .unwrap();
    let reply = admin
        .post(
            &format!("/admin/people/{eve}"),
            json!({ "roles": ["administrator"] }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        reply
            .body
            .contains("Roles can be given once the account is confirmed.")
    );
    let roles = sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM user_roles WHERE user_id = $1"#,
        eve
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(roles, 0);
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn moving_content_around_needs_the_right_to_edit_it(db: PgPool) {
    let (visitor, admin, _) = moderated_site(&db).await;
    admin.post("/node/add/article", article("Live", None)).await;
    admin
        .post("/admin/roles", json!({ "id": "pager", "label": "Pager" }))
        .await;
    // What the migration gives to anyone who may create some content, and no
    // right to edit articles.
    let granted = [
        "access content",
        "create page content",
        "use editorial transition create_draft",
        "use editorial transition submit",
        "use editorial transition send_back",
        "use editorial transition restore",
    ];
    for permission in granted {
        let grant = json!({ "role": "pager", "permission": permission, "granted": true });
        admin.post("/admin/permissions", grant).await;
    }
    let role = drust_auth::RoleId::new("pager").unwrap();
    User::create(&db, "pat", PASSWORD, &[role]).await.unwrap();
    let pat = visitor.log_in("pat").await;

    let page = admin.get("/hello").await.props();
    let id = &page["node"]["id"];
    let change = json!({ "state": "review", "revision": page["moderation"]["revision"] });
    let url = format!("/node/{id}/state");
    assert_eq!(pat.post(&url, change).await.status, StatusCode::FORBIDDEN);
    assert_eq!(
        pat.get(&format!("/node/{id}/edit")).await.status,
        StatusCode::FORBIDDEN
    );
    // Nothing was saved.
    assert_eq!(
        admin.get("/hello").await.props()["moderation"]["draft"],
        Value::Null
    );
}

/// Adds a role with these permissions and a person who has it.
async fn person_with(db: &PgPool, admin: &Client, role: &str, permissions: &[&str]) {
    admin
        .post("/admin/roles", json!({ "id": role, "label": role }))
        .await;
    for permission in permissions {
        let grant = json!({ "role": role, "permission": permission, "granted": true });
        assert_eq!(
            admin.post("/admin/permissions", grant).await.status,
            StatusCode::SEE_OTHER
        );
    }
    let name = role;
    let role = drust_auth::RoleId::new(role).unwrap();
    User::create(db, name, PASSWORD, &[role]).await.unwrap();
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn reviewers_can_send_content_back_but_not_edit_it(db: PgPool) {
    let (visitor, admin, ada) = moderated_site(&db).await;
    let mut node = article("Draft", None);
    node["state"] = json!("review");
    let url = ada.post("/node/add/article", node).await.location.unwrap();
    // What migration 0017 gives to those who could publish.
    let permissions = [
        "access content",
        "view any unpublished content",
        "use editorial transition publish",
        "use editorial transition send_back",
        "use editorial transition create_draft",
    ];
    person_with(&db, &admin, "reviewer", &permissions).await;
    let grace = visitor.log_in("reviewer").await;

    let page = grace.get(&url).await.props();
    let id = page["node"]["id"].clone();
    let fields = admin.get(&format!("/node/{id}/edit")).await.props()["node"]["fields"].clone();
    assert_eq!(page["canEdit"], false);
    assert_eq!(
        state_ids(&page["moderation"]["changes"]),
        json!(["draft", "published"])
    );
    // They cannot change what the content says.
    let edit = format!("/node/{id}/edit");
    let revision = page["moderation"]["revision"].as_i64();
    let mut change = article("Changed by a reviewer", revision);
    change["state"] = json!("draft");
    assert_eq!(grace.get(&edit).await.status, StatusCode::FORBIDDEN);
    assert_eq!(
        grace.post(&edit, change).await.status,
        StatusCode::FORBIDDEN
    );

    let back = json!({ "state": "draft", "revision": revision });
    let state = format!("/node/{id}/state");
    assert_eq!(grace.post(&state, back).await.status, StatusCode::SEE_OTHER);
    // The content is as it was, and only the state changed.
    let page = admin.get(&format!("/node/{id}/edit")).await.props();
    assert_eq!(page["node"]["state"], "draft");
    assert_eq!(page["node"]["title"], "Draft");
    assert_eq!(page["node"]["fields"], fields);
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn a_restore_that_is_not_valid_shows_the_version_being_restored(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    let mut first = article("First", None);
    first["fields"] = json!({});
    admin.post("/node/add/article", first).await;
    let id = admin.get("/hello").await.props()["node"]["id"].to_string();
    let edit = format!("/node/{id}/edit");
    let revision = admin.get(&edit).await.props()["node"]["revision"].as_i64();
    admin.post(&edit, article("Second", revision)).await;
    let history = format!("/node/{id}/history");
    let first = admin.get(&history).await.props()["revisions"][1]["id"].clone();

    // Later, the body becomes required.
    let url = "/admin/types/article";
    let original = admin.get(url).await.props()["type"].take();
    let mut changed = original.clone();
    for field in changed["fields"].as_array_mut().unwrap() {
        if field["name"] == "body" {
            field["required"] = json!(true);
        }
    }
    let reply = admin
        .post(url, json!({ "original": original, "changed": changed }))
        .await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER, "{}", reply.body);

    let reply = admin
        .post(&format!("{history}/{first}/restore"), json!({}))
        .await;
    assert_eq!(
        reply.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        reply.body
    );
    let props = reply.props();
    assert_eq!(props["node"]["title"], "First");
    assert_eq!(props["node"]["fields"], json!({}));
    assert!(props["errors"]["fields.body"].is_string(), "{props}");
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn restoring_explains_when_the_workflow_has_no_way_back(db: PgPool) {
    let (visitor, admin, _) = moderated_site(&db).await;
    admin
        .post("/node/add/article", article("First", None))
        .await;
    let page = admin.get("/hello").await.props();
    let id = page["node"]["id"].clone();
    let edit = format!("/node/{id}/edit");
    let revision = page["moderation"]["revision"].as_i64();
    let mut second = article("Second", revision);
    second["state"] = json!("published");
    admin.post(&edit, second).await;

    // They may edit and restore, but have no transition back to a draft, which
    // is where restored content starts.
    let permissions = [
        "access content",
        "edit any article content",
        "view any unpublished content",
        "view all revisions",
        "revert all revisions",
        "use editorial transition publish",
    ];
    person_with(&db, &admin, "restorer", &permissions).await;
    let rita = visitor.log_in("restorer").await;
    let history = format!("/node/{id}/history");
    let revisions = admin.get(&history).await.props()["revisions"].take();
    let first = revisions[1]["id"].clone();
    let reply = rita
        .post(&format!("{history}/{first}/restore"), json!({}))
        .await;
    assert_eq!(
        reply.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        reply.body
    );
    assert!(reply.body.contains("cannot be restored"), "{}", reply.body);
}

/// The page as someone with this `Cookie` header gets it.
async fn html_with_cookie(client: &Client, url: &str, cookie: &str) -> Reply {
    // A logged-in client sends its session too.
    let cookie = match &client.cookie {
        Some(session) => format!("{session}; {cookie}"),
        None => cookie.to_owned(),
    };
    let client = Client {
        router: client.router.clone(),
        cookie: Some(cookie),
    };
    client
        .send(Request::get(url).body(Body::empty()).unwrap())
        .await
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn the_chosen_mode_is_on_the_html_and_never_shared_through_the_cache(db: PgPool) {
    let visitor = Client::site(&db).await;
    let dark = html_with_cookie(&visitor, "/", "mode=dark").await;
    assert!(
        dark.body
            .contains(r#"<html data-mode="dark" lang="en" data-theme="default">"#),
        "{}",
        dark.body
    );
    // The same page again, which the cache now holds, for people who chose
    // otherwise or not at all.
    let light = html_with_cookie(&visitor, "/", "other=1; mode=light").await;
    assert!(light.body.contains(r#"<html data-mode="light" lang="en""#));
    for plain in [
        html(&visitor, "/").await,
        html_with_cookie(&visitor, "/", "mode=purple").await,
    ] {
        assert_eq!(plain.status, StatusCode::OK);
        assert!(!plain.body.contains("data-mode"), "{}", plain.body);
    }
    // Page data for the browser has no HTML to change.
    let request = Request::get("/")
        .header("cookie", "mode=dark")
        .header("x-inertia", "true")
        .header(
            "x-inertia-version",
            visitor.get("/").await.props()["version"]
                .as_str()
                .unwrap_or(""),
        );
    let data = visitor.send(request.body(Body::empty()).unwrap()).await;
    assert!(!data.body.contains("data-mode"));

    // Administration pages too.
    let admin = visitor.log_in("admin").await;
    let page = html_with_cookie(&admin, "/admin/site", "mode=dark").await;
    assert!(page.body.contains(r#"data-mode="dark""#));
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn the_chosen_themes_reach_the_page_data_and_the_html(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    assert_eq!(visitor.get("/").await.props()["theme"], "default");
    assert!(
        html(&visitor, "/")
            .await
            .body
            .contains(r#"<html lang="en" data-theme="default">"#)
    );

    let original = admin.get("/admin/site").await.props()["settings"].take();
    let mut changed = original.clone();
    changed["theme"] = json!("fjord");
    changed["admin_theme"] = json!("fjord-admin");
    let change = json!({ "original": original, "changed": changed });
    assert_eq!(
        admin.post("/admin/site", change).await.status,
        StatusCode::SEE_OTHER
    );

    // Public pages and administration pages have their own.
    assert_eq!(visitor.get("/").await.props()["theme"], "fjord");
    assert_eq!(
        admin.get("/admin/site").await.props()["theme"],
        "fjord-admin"
    );
    assert!(
        html(&visitor, "/")
            .await
            .body
            .contains(r#"<html lang="en" data-theme="fjord">"#)
    );
    assert!(
        html(&admin, "/admin/site")
            .await
            .body
            .contains(r#"data-theme="fjord-admin""#)
    );
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn theme_ids_that_could_not_be_folder_names_are_refused(db: PgPool) {
    let admin = Client::site(&db).await.log_in("admin").await;
    let original = admin.get("/admin/site").await.props()["settings"].take();
    for theme in ["", "Fjord", r#"x" onload="y"#, "a b"] {
        let mut changed = original.clone();
        changed["theme"] = json!(theme);
        let change = json!({ "original": original, "changed": changed });
        let reply = admin.post("/admin/site", change).await;
        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY, "{theme}");
        assert_eq!(reply.props()["errors"]["theme"], "Choose a theme.");
    }
}

/// Themes only set CSS variables that `app.css` and the default theme use, so
/// that no page can look broken in one of them.
#[test]
fn every_theme_only_sets_known_variables() {
    let themes = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../frontend/src/themes");
    let index = std::fs::read_to_string(themes.join("index.ts")).unwrap();
    let known: Vec<String> =
        variables(&std::fs::read_to_string(themes.join("default/theme.css")).unwrap());
    assert!(known.len() >= 8, "{known:?}");
    let mut count = 0;
    for folder in std::fs::read_dir(&themes).unwrap() {
        let folder = folder.unwrap();
        if !folder.file_type().unwrap().is_dir() {
            continue;
        }
        let id = folder.file_name().into_string().unwrap();
        count += 1;
        assert!(index.contains(&format!("id: '{id}'")), "{id} is not listed");
        let css = std::fs::read_to_string(folder.path().join("theme.css")).unwrap();
        if id != "default" {
            assert!(
                css.contains(&format!(r#":root[data-theme='{id}']"#)),
                "{id}"
            );
        }
        for name in variables(&css) {
            assert!(
                known.contains(&name),
                "{id} sets {name}, which pages do not use"
            );
        }
    }
    assert!(count >= 2);
}

/// Names of the custom properties that the CSS sets.
fn variables(css: &str) -> Vec<String> {
    let comments = css
        .split("*/")
        .map(|part| part.split("/*").next().unwrap_or(""));
    let css: String = comments.collect();
    css.lines()
        .filter_map(|line| line.trim().strip_prefix("--"))
        .filter_map(|line| line.split(':').next())
        .map(|name| format!("--{name}"))
        .collect()
}

/// A module that adds a permission, a field type, a block type, a link, a
/// status check and a scheduled task.
mod weather {
    use std::{sync::Arc, time::Duration};

    use async_trait::async_trait;
    use drust_auth::{Permission, PermissionId};
    use drust_core::{CacheMetadata, FieldType, FieldValue, Plugin};
    use drust_extend::{AdminLink, Module, SiteDefinition};
    use drust_layout::{BlockContent, BlockType, Known, Layout, Viewer};
    use drust_system::{CheckResult, ScheduledTask, Severity, StatusCheck};
    use serde_json::{Value, json};

    pub const VIEW: PermissionId = PermissionId::new("view the weather");

    pub struct Weather;
    struct Temperature;
    struct Forecast;
    struct Sunny;
    struct Measure;

    impl Plugin for Temperature {
        fn id(&self) -> &str {
            "temperature"
        }
        fn label(&self) -> &str {
            "Temperature"
        }
    }

    impl FieldType for Temperature {
        fn validate(&self, _: &FieldValue) -> drust_core::Result<()> {
            Ok(())
        }
        fn widget(&self) -> &str {
            "TextInput"
        }
        fn formatter(&self) -> &str {
            "Text"
        }
    }

    impl Plugin for Forecast {
        fn id(&self) -> &str {
            "forecast"
        }
        fn label(&self) -> &str {
            "Forecast"
        }
    }

    #[async_trait]
    impl BlockType for Forecast {
        fn check(&self, _: &Known, settings: Value) -> drust_entity::Result<Value> {
            Ok(settings)
        }
        async fn build(
            &self,
            _: &Layout,
            _: &Value,
            _: Viewer<'_>,
        ) -> drust_entity::Result<BlockContent> {
            Ok(BlockContent {
                component: "Text",
                props: Some(json!({ "html": "<p>Sunny</p>" })),
                cache: CacheMetadata::default(),
            })
        }
    }

    #[async_trait]
    impl StatusCheck for Sunny {
        async fn check(&self) -> Vec<CheckResult> {
            vec![CheckResult::new("Weather", Severity::Fine, "Sunny.")]
        }
    }

    #[async_trait]
    impl ScheduledTask for Measure {
        fn name(&self) -> &str {
            "measure the weather"
        }
        fn every(&self) -> Duration {
            Duration::from_secs(60)
        }
        async fn run(&self) -> drust_system::Result<()> {
            Ok(())
        }
    }

    impl Module for Weather {
        fn id(&self) -> &str {
            "weather"
        }
        fn label(&self) -> &str {
            "Weather"
        }
        fn permissions(&self, _: &SiteDefinition) -> Vec<Permission> {
            vec![Permission {
                id: VIEW,
                title: "View the weather".into(),
                provider: "weather".into(),
                restricted: false,
            }]
        }
        fn field_types(&self) -> Vec<Arc<dyn FieldType>> {
            vec![Arc::new(Temperature)]
        }
        fn block_types(&self) -> Vec<Arc<dyn BlockType>> {
            vec![Arc::new(Forecast)]
        }
        fn admin_links(&self) -> Vec<AdminLink> {
            vec![AdminLink::new("Weather", "/admin/weather", VIEW)]
        }
        fn status_checks(&self) -> Vec<Arc<dyn StatusCheck>> {
            vec![Arc::new(Sunny)]
        }
        fn scheduled_tasks(&self) -> Vec<Arc<dyn ScheduledTask>> {
            vec![Arc::new(Measure)]
        }
    }
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn what_a_module_adds_appears_on_the_site(db: PgPool) {
    setup(&db, "admin", PASSWORD).await.unwrap();
    let files = Arc::new(InMemory::new());
    let added: Vec<Arc<dyn drust_extend::Module>> = vec![Arc::new(weather::Weather)];
    let modules = drust_web::modules_with(&db, files.clone(), added).unwrap();
    let app = App::with_modules(db.clone(), files, Assets::default(), true, modules).unwrap();
    let visitor = Client {
        router: router(app),
        cookie: None,
    };
    let admin = visitor.log_in("admin").await;

    let permissions = admin.get("/admin/permissions").await.props();
    let ids: Vec<_> = permissions["permissions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|permission| permission["id"].as_str().unwrap())
        .collect();
    assert!(ids.contains(&"view the weather"));
    let types = admin.get("/admin/types").await.props();
    let field_types = types["fieldTypes"].to_string();
    assert!(field_types.contains("temperature"), "{field_types}");
    let blocks = admin.get("/admin/blocks").await.props();
    let block_types = blocks["options"]["blockTypes"].to_string();
    assert!(block_types.contains("forecast"), "{block_types}");
    assert!(link_labels(&admin.get("/").await.props()).contains(&"Weather".to_owned()));
    let status = admin.get("/admin/reports/status").await.props().to_string();
    assert!(status.contains("Sunny."), "{status}");

    // The link is only for those who have the permission.
    admin
        .post("/admin/roles", json!({ "id": "viewer", "label": "Viewer" }))
        .await;
    let role = drust_auth::RoleId::new("viewer").unwrap();
    User::create(&db, "vi", PASSWORD, &[role]).await.unwrap();
    let vi = visitor.log_in("vi").await;
    assert!(link_labels(&vi.get("/").await.props()).is_empty());
    let grant = json!({ "role": "viewer", "permission": "view the weather", "granted": true });
    admin.post("/admin/permissions", grant).await;
    assert_eq!(link_labels(&vi.get("/").await.props()), ["Weather"]);
}

fn check_message(status: &Value, title: &str) -> (String, String) {
    let check = status["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|check| check["title"] == title)
        .unwrap();
    (
        check["severity"].as_str().unwrap().to_owned(),
        check["message"].as_str().unwrap().to_owned(),
    )
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn the_status_page_shows_the_cookie_setting_in_use(db: PgPool) {
    setup(&db, "admin", PASSWORD).await.unwrap();
    for (secure, severity) in [(false, "warning"), (true, "fine")] {
        let app = App::new(
            db.clone(),
            Arc::new(InMemory::new()),
            Assets::default(),
            secure,
        )
        .unwrap();
        let visitor = Client {
            router: router(app),
            cookie: None,
        };
        let login = json!({ "name": "admin", "password": PASSWORD });
        let cookie = visitor.post("/user/login", login).await.cookie.unwrap();
        let admin = Client {
            router: visitor.router.clone(),
            cookie: cookie.split(';').next().map(str::to_owned),
        };
        let status = admin.get("/admin/reports/status").await.props();
        assert_eq!(check_message(&status, "Secure cookies").0, severity);
    }
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn a_module_cannot_reuse_the_id_of_another(db: PgPool) {
    struct Imposter(&'static str);
    impl drust_extend::Module for Imposter {
        fn id(&self) -> &str {
            self.0
        }
        fn label(&self) -> &str {
            "Imposter"
        }
    }
    for id in ["web", "entity"] {
        let added: Vec<Arc<dyn drust_extend::Module>> = vec![Arc::new(Imposter(id))];
        let error = drust_web::modules_with(&db, Arc::new(InMemory::new()), added)
            .err()
            .unwrap();
        assert!(error.to_string().contains(id), "{error}");
    }
}

mod webhook_pages {
    use drust_core::SecretKey;
    use drust_webhooks::{Key, Webhooks};

    use super::*;

    const KEY: &str = "MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY=";

    /// A site where webhooks have a key, and may use local addresses.
    async fn site(db: &PgPool, key: Option<&str>) -> Client {
        setup(db, "admin", PASSWORD).await.unwrap();
        let files = Arc::new(InMemory::new());
        let key = key.map_or(Key::Missing, |key| {
            Key::Ready(SecretKey::parse(key).unwrap())
        });
        let hooks = Webhooks::new(db.clone(), key, true);
        let modules = drust_web::modules_with(db, files.clone(), vec![])
            .unwrap()
            .with(drust_extend::webhooks_with(hooks));
        let app = App::with_modules(db.clone(), files, Assets::default(), true, modules).unwrap();
        Client {
            router: router(app),
            cookie: None,
        }
    }

    fn hook() -> Value {
        json!({
            "label": "Rebuild",
            "url": "http://127.0.0.1:9/hook",
            "events": ["content.published"],
            "content_types": [],
            "active": true
        })
    }

    #[sqlx::test(migrator = "drust_db::MIGRATOR")]
    async fn only_people_with_the_permission_see_the_pages(db: PgPool) {
        let visitor = site(&db, Some(KEY)).await;
        let admin = visitor.log_in("admin").await;
        admin
            .post("/admin/roles", json!({ "id": "editor", "label": "Editor" }))
            .await;
        let role = drust_auth::RoleId::new("editor").unwrap();
        User::create(&db, "ed", PASSWORD, &[role]).await.unwrap();
        let ed = visitor.log_in("ed").await;

        for url in [
            "/admin/config/webhooks",
            "/admin/config/add-webhook",
            "/admin/config/webhooks/1",
            "/admin/config/webhooks/1/secret",
        ] {
            assert_ne!(admin.get(url).await.status, StatusCode::FORBIDDEN, "{url}");
            assert_eq!(ed.get(url).await.status, StatusCode::FORBIDDEN, "{url}");
            assert_ne!(visitor.get(url).await.status, StatusCode::OK, "{url}");
        }
        for url in [
            "/admin/config/add-webhook",
            "/admin/config/webhooks/1",
            "/admin/config/webhooks/1/secret",
            "/admin/config/webhooks/1/test",
            "/admin/config/webhooks/1/delete",
        ] {
            assert_eq!(
                ed.post(url, hook()).await.status,
                StatusCode::FORBIDDEN,
                "{url}"
            );
        }
        let count = sqlx::query_scalar!("SELECT count(*) FROM webhook")
            .fetch_one(&db)
            .await
            .unwrap();
        assert_eq!(count, Some(0));
        assert!(!link_labels(&ed.get("/").await.props()).contains(&"Webhooks".to_owned()));
        assert!(link_labels(&admin.get("/").await.props()).contains(&"Webhooks".to_owned()));
    }

    #[sqlx::test(migrator = "drust_db::MIGRATOR")]
    async fn the_address_of_a_new_secret_leads_back_to_the_webhook(db: PgPool) {
        let admin = site(&db, Some(KEY)).await.log_in("admin").await;
        admin.post("/admin/config/add-webhook", hook()).await;
        let stored = || async {
            sqlx::query_scalar!("SELECT secret FROM webhook")
                .fetch_one(&db)
                .await
                .unwrap()
        };
        let before = stored().await;
        // On a reload, or going back where the history kept no copy.
        let again = admin.get("/admin/config/webhooks/1/secret").await;
        assert_eq!(again.status, StatusCode::SEE_OTHER);
        assert_eq!(again.location.as_deref(), Some("/admin/config/webhooks/1"));
        assert!(!again.body.contains("whsec_"));
        // It makes no new secret.
        assert_eq!(stored().await, before);
        let missing = admin.get("/admin/config/webhooks/2/secret").await;
        assert_eq!(missing.status, StatusCode::NOT_FOUND);
    }

    #[sqlx::test(migrator = "drust_db::MIGRATOR")]
    async fn the_secret_is_shown_once_when_the_webhook_is_made(db: PgPool) {
        let admin = site(&db, Some(KEY)).await.log_in("admin").await;
        let made = admin.post("/admin/config/add-webhook", hook()).await;
        assert_eq!(made.status, StatusCode::OK);
        let secret = made.props()["secret"].as_str().unwrap().to_owned();
        assert!(secret.starts_with("whsec_"));

        for url in ["/admin/config/webhooks", "/admin/config/webhooks/1"] {
            let page = admin.get(url).await;
            assert_eq!(page.status, StatusCode::OK, "{url}");
            assert!(
                !page.body.contains(&secret) && !page.body.contains("whsec_"),
                "{url}"
            );
        }
        let newer = admin
            .post("/admin/config/webhooks/1/secret", json!({}))
            .await;
        assert_ne!(newer.props()["secret"].as_str().unwrap(), secret);
        // Neither page may be kept by the browser or its history.
        for page in [&made, &newer] {
            assert_eq!(page.cache.as_deref(), Some("no-store"));
            let object: Value = serde_json::from_str(&page.body).unwrap();
            assert_eq!(object["encryptHistory"], json!(true));
        }
        let list: Value =
            serde_json::from_str(&admin.get("/admin/config/webhooks").await.body).unwrap();
        assert_eq!(list["encryptHistory"], json!(false));
        let stored = sqlx::query_scalar!("SELECT secret FROM webhook")
            .fetch_one(&db)
            .await
            .unwrap();
        assert!(!String::from_utf8_lossy(&stored).contains("whsec_"));
    }

    #[sqlx::test(migrator = "drust_db::MIGRATOR")]
    async fn a_mistake_is_shown_next_to_its_field_and_nothing_is_saved(db: PgPool) {
        let admin = site(&db, Some(KEY)).await.log_in("admin").await;
        let mut wrong = hook();
        wrong["events"] = json!([]);
        wrong["label"] = json!(" ");
        let reply = admin.post("/admin/config/add-webhook", wrong).await;
        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
        let errors = &reply.props()["errors"];
        assert!(errors["events"].is_string() && errors["label"].is_string());
        let count = sqlx::query_scalar!("SELECT count(*) FROM webhook")
            .fetch_one(&db)
            .await
            .unwrap();
        assert_eq!(count, Some(0));
    }

    #[sqlx::test(migrator = "drust_db::MIGRATOR")]
    async fn without_secret_key_the_pages_and_the_status_page_say_that_webhooks_are_off(
        db: PgPool,
    ) {
        let admin = site(&db, None).await.log_in("admin").await;
        let list = admin.get("/admin/config/webhooks").await.props();
        assert!(list["off"].as_str().unwrap().contains("SECRET_KEY"));
        let reply = admin.post("/admin/config/add-webhook", hook()).await;
        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
        let status = admin.get("/admin/reports/status").await.props();
        let (severity, message) = check_message(&status, "Webhooks");
        assert_eq!(severity, "problem");
        assert!(message.contains("SECRET_KEY"), "{message}");
    }

    #[sqlx::test(migrator = "drust_db::MIGRATOR")]
    async fn editing_or_testing_a_webhook_without_secret_key_says_so_and_is_not_an_error(
        db: PgPool,
    ) {
        sqlx::query!(
            "INSERT INTO webhook (label, url, events, secret) \
             VALUES ('Old', 'https://example.com/h', '{content.published}', '\\x00')"
        )
        .execute(&db)
        .await
        .unwrap();
        let admin = site(&db, None).await.log_in("admin").await;
        for url in [
            "/admin/config/webhooks/1",
            "/admin/config/webhooks/1/test",
            "/admin/config/webhooks/1/secret",
        ] {
            let reply = admin.post(url, hook()).await;
            assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY, "{url}");
            let message = reply.props()["errors"]["form"].as_str().unwrap().to_owned();
            assert!(message.contains("SECRET_KEY"), "{url}: {message}");
        }
    }

    #[sqlx::test(migrator = "drust_db::MIGRATOR")]
    async fn a_test_request_is_queued_and_a_webhook_can_be_deleted(db: PgPool) {
        let admin = site(&db, Some(KEY)).await.log_in("admin").await;
        admin.post("/admin/config/add-webhook", hook()).await;
        let reply = admin.post("/admin/config/webhooks/1/test", json!({})).await;
        assert_eq!(reply.status, StatusCode::SEE_OTHER);
        let queued =
            sqlx::query_scalar!("SELECT count(*) FROM jobs WHERE kind = 'webhook.deliver'")
                .fetch_one(&db)
                .await
                .unwrap();
        assert_eq!(queued, Some(1));
        let reply = admin
            .post("/admin/config/webhooks/1/delete", json!({}))
            .await;
        assert_eq!(reply.status, StatusCode::SEE_OTHER);
        assert_eq!(
            admin.get("/admin/config/webhooks/1").await.status,
            StatusCode::NOT_FOUND
        );
    }
}

fn draft_article(title: &str, alias: &str) -> Value {
    let mut node = article(title, None);
    node["state"] = json!("draft");
    node["alias"] = json!(alias);
    node
}

/// The items of the content list as the bulk action takes them.
fn items(list: &Value) -> Value {
    let items = list["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|node| json!({ "id": node["id"], "revision": node["revision"] }));
    Value::Array(items.collect())
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn bulk_publishing_skips_what_the_visitor_may_not_publish_and_says_so(db: PgPool) {
    let (visitor, admin, ada) = moderated_site(&db).await;
    admin
        .post("/node/add/article", draft_article("One", "/one"))
        .await;
    admin
        .post("/node/add/article", draft_article("Two", "/two"))
        .await;
    let list = ada.get("/admin/content?state=draft").await.props();
    assert_eq!(list["total"], 2);
    let publish =
        |items: Value| json!({ "action": "transition", "state": "published", "items": items });

    let reply = ada.post("/admin/content/bulk", publish(items(&list))).await;
    let report = reply.props()["report"].clone();
    assert_eq!(report["done"], 0);
    assert_eq!(report["refused"].as_array().unwrap().len(), 2);
    assert_eq!(
        report["refused"][0]["reason"],
        "You are not allowed to do this."
    );
    assert_eq!(visitor.get("/one").await.status, StatusCode::FORBIDDEN);

    // One item of the two goes through for someone who may publish.
    let list = admin.get("/admin/content?state=draft").await.props();
    let reply = admin
        .post("/admin/content/bulk", publish(items(&list)))
        .await;
    let report = reply.props()["report"].clone();
    assert_eq!(
        (report["done"].clone(), report["action"].clone()),
        (json!(2), json!("moved to “Published”"))
    );
    assert_eq!(visitor.get("/one").await.status, StatusCode::OK);
    assert_eq!(visitor.get("/two").await.status, StatusCode::OK);
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn a_bulk_action_on_content_that_changed_in_the_meantime_reports_it(db: PgPool) {
    let (visitor, admin, _ada) = moderated_site(&db).await;
    admin
        .post("/node/add/article", draft_article("One", "/one"))
        .await;
    let list = admin.get("/admin/content?state=draft").await.props();
    let stale = items(&list);
    // Someone else saves another version.
    let id = list["nodes"][0]["id"].clone();
    let form = admin.get(&format!("/node/{id}/edit")).await.props();
    let mut changed = draft_article("One, changed", "/one");
    changed["revision"] = form["node"]["revision"].clone();
    admin.post(&format!("/node/{id}/edit"), changed).await;

    let action = json!({ "action": "transition", "state": "published", "items": stale });
    let report = admin.post("/admin/content/bulk", action).await.props()["report"].clone();
    assert_eq!(report["done"], 0);
    assert_eq!(
        report["refused"][0]["reason"],
        "Someone else changed it. Open it and try again."
    );
    assert_eq!(visitor.get("/one").await.status, StatusCode::FORBIDDEN);
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn bulk_actions_take_at_most_a_hundred_items_and_only_from_people_logged_in(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    let many: Vec<Value> = (1..=101)
        .map(|id| json!({ "id": id, "revision": 1 }))
        .collect();
    let reply = admin
        .post(
            "/admin/content/bulk",
            json!({ "action": "delete", "items": many }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(reply.body.contains("at most 100"), "{}", reply.body);
    let none = admin
        .post(
            "/admin/content/bulk",
            json!({ "action": "delete", "items": [] }),
        )
        .await;
    assert_eq!(none.status, StatusCode::UNPROCESSABLE_ENTITY);
    let one = json!({ "action": "delete", "items": [{ "id": 1, "revision": 1 }] });
    assert_eq!(
        visitor.post("/admin/content/bulk", one).await.status,
        StatusCode::FORBIDDEN
    );
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn bulk_delete_checks_each_item_as_a_single_delete_would(db: PgPool) {
    let (visitor, admin, ada) = moderated_site(&db).await;
    admin
        .post("/node/add/article", draft_article("One", "/one"))
        .await;
    admin
        .post("/node/add/article", draft_article("Two", "/two"))
        .await;
    let list = admin.get("/admin/content").await.props();
    let delete = json!({ "action": "delete", "items": items(&list) });
    // Ada may edit articles but not delete them.
    let report = ada
        .post("/admin/content/bulk", delete.clone())
        .await
        .props()["report"]
        .clone();
    assert_eq!(
        (
            report["done"].clone(),
            report["refused"].as_array().unwrap().len()
        ),
        (json!(0), 2)
    );
    let report = admin.post("/admin/content/bulk", delete).await.props()["report"].clone();
    assert_eq!(report["done"], 2);
    assert_eq!(report["action"], "deleted");
    assert_eq!(admin.get("/admin/content").await.props()["total"], 0);
    let _ = visitor;
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn the_content_list_filters_by_title_and_type_and_counts_what_it_shows(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    for (title, alias) in [("Alpha one", "/a1"), ("Alpha two", "/a2"), ("Beta", "/b")] {
        let mut node = article(title, None);
        node["alias"] = json!(alias);
        admin.post("/node/add/article", node).await;
    }
    let list = admin.get("/admin/content?q=alpha").await.props();
    assert_eq!(
        (
            list["total"].clone(),
            list["nodes"].as_array().unwrap().len()
        ),
        (json!(2), 2)
    );
    assert_eq!(list["q"], "alpha");
    let list = admin
        .get("/admin/content?q=&type=article&page=7")
        .await
        .props();
    assert_eq!(
        (
            list["total"].clone(),
            list["page"].clone(),
            list["pages"].clone()
        ),
        (json!(3), json!(1), json!(1))
    );
    assert_eq!(
        admin.get("/admin/content?type=nothing").await.props()["total"],
        0
    );
    assert_eq!(
        visitor.get("/admin/content").await.status,
        StatusCode::FORBIDDEN
    );
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn a_content_type_is_deleted_by_those_who_may_and_only_when_unused(db: PgPool) {
    let (_visitor, admin, ada) = moderated_site(&db).await;
    admin.post("/node/add/article", article("Live", None)).await;
    assert_eq!(
        ada.post("/admin/types/article/delete", json!({}))
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    let refused = admin.post("/admin/types/article/delete", json!({})).await;
    assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        refused.body.contains("1 piece of content"),
        "{}",
        refused.body
    );
    admin
        .post(
            "/admin/types",
            json!({ "id": "spare", "label": "Spare", "fields": [] }),
        )
        .await;
    let reply = admin.post("/admin/types/spare/delete", json!({})).await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER);
    assert_eq!(
        admin.get("/admin/types/spare").await.status,
        StatusCode::NOT_FOUND
    );
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn a_vocabulary_is_deleted_only_by_those_who_administer_taxonomy_and_when_unused(db: PgPool) {
    let (_visitor, admin, ada) = moderated_site(&db).await;
    admin
        .post(
            "/admin/taxonomy",
            json!({ "id": "spare", "label": "Spare" }),
        )
        .await;
    admin
        .post("/admin/taxonomy/spare", json!({ "name": "One" }))
        .await;
    assert_eq!(
        ada.post("/admin/taxonomy/spare/delete", json!({}))
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    let refused = admin.post("/admin/taxonomy/spare/delete", json!({})).await;
    assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(refused.body.contains("1 term"), "{}", refused.body);
    let term = admin.get("/admin/taxonomy/spare").await.props()["terms"][0]["id"].clone();
    admin
        .post(&format!("/admin/terms/{term}/delete"), json!({}))
        .await;
    let reply = admin.post("/admin/taxonomy/spare/delete", json!({})).await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER);
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn the_history_is_paged(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    admin.post("/node/add/article", article("Busy", None)).await;
    let page = admin.get("/hello").await.props();
    let id = page["node"]["id"].clone();
    let mut revision = page["node"]["revision"].clone();
    for index in 0..54 {
        let form = admin.get(&format!("/node/{id}/edit")).await.props();
        revision = form["node"]["revision"].clone();
        admin
            .post(
                &format!("/node/{id}/edit"),
                article(&format!("Busy {index}"), revision.as_i64()),
            )
            .await;
    }
    let _ = revision;
    let first = admin.get(&format!("/node/{id}/history")).await.props();
    assert_eq!(first["revisions"].as_array().unwrap().len(), 50);
    assert_eq!(
        (first["page"].clone(), first["pages"].clone()),
        (json!(1), json!(2))
    );
    let second = admin
        .get(&format!("/node/{id}/history?page=2"))
        .await
        .props();
    assert_eq!(second["revisions"].as_array().unwrap().len(), 5);
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn a_role_with_a_transition_out_of_a_state_can_see_content_in_it_and_nothing_more(
    db: PgPool,
) {
    let (visitor, admin, _ada) = moderated_site(&db).await;
    admin.post("/node/add/article", article("Old", None)).await;
    admin
        .post("/node/add/article", draft_article("Wip", "/wip"))
        .await;
    let page = admin.get("/hello").await.props();
    let id = page["node"]["id"].clone();
    let archive = json!({ "state": "archived", "revision": page["moderation"]["revision"] });
    admin.post(&format!("/node/{id}/state"), archive).await;
    admin
        .post("/admin/roles", json!({ "id": "keeper", "label": "Keeper" }))
        .await;
    let grant = json!({ "role": "keeper", "permission": "use editorial transition restore", "granted": true });
    admin.post("/admin/permissions", grant).await;
    let role = drust_auth::RoleId::new("keeper").unwrap();
    User::create(&db, "kim", PASSWORD, &[role]).await.unwrap();
    let kim = visitor.log_in("kim").await;

    assert_eq!(visitor.get("/hello").await.status, StatusCode::FORBIDDEN);
    assert_eq!(kim.get("/hello").await.status, StatusCode::OK);
    // Not the draft, which no transition of theirs leaves.
    assert_eq!(kim.get("/wip").await.status, StatusCode::FORBIDDEN);
    // Not editing, deleting or restoring.
    assert_eq!(
        kim.get(&format!("/node/{id}/edit")).await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        kim.post(&format!("/node/{id}/delete"), json!({}))
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    let list = kim.get("/admin/content").await.props();
    assert_eq!(list["total"], 1);
    assert_eq!(list["nodes"][0]["title"], "Old");
    assert_eq!(list["nodes"][0]["canEdit"], false);
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn an_anonymous_role_with_a_transition_permission_still_sees_nothing_in_that_state(
    db: PgPool,
) {
    let (visitor, admin, _ada) = moderated_site(&db).await;
    admin.post("/node/add/article", article("Old", None)).await;
    let page = admin.get("/hello").await.props();
    let id = page["node"]["id"].clone();
    let archive = json!({ "state": "archived", "revision": page["moderation"]["revision"] });
    admin.post(&format!("/node/{id}/state"), archive).await;
    assert_eq!(visitor.get("/hello").await.status, StatusCode::FORBIDDEN);
    let grant = json!({ "role": "anonymous", "permission": "use editorial transition restore", "granted": true });
    admin.post("/admin/permissions", grant).await;
    assert_eq!(visitor.get("/hello").await.status, StatusCode::FORBIDDEN);
    assert_eq!(visitor.get("/hello").await.status, StatusCode::FORBIDDEN);
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn the_bulk_report_names_only_content_the_visitor_may_view(db: PgPool) {
    let (visitor, admin, _ada) = moderated_site(&db).await;
    admin
        .post("/node/add/article", draft_article("Secret plan", "/secret"))
        .await;
    let list = admin.get("/admin/content").await.props();
    let id = list["nodes"][0]["id"].clone();
    let revision = list["nodes"][0]["revision"].clone();
    User::create(&db, "bob", PASSWORD, &[]).await.unwrap();
    let bob = visitor.log_in("bob").await;
    assert_eq!(bob.get("/secret").await.status, StatusCode::FORBIDDEN);
    for items in [
        json!([{ "id": id, "revision": revision }]),
        json!([{ "id": id, "revision": 0 }]),
        json!([{ "id": 999999, "revision": 0 }]),
    ] {
        let reply = bob
            .post(
                "/admin/content/bulk",
                json!({ "action": "delete", "items": items }),
            )
            .await;
        assert!(!reply.body.contains("Secret plan"), "{}", reply.body);
        let refused = reply.props()["report"]["refused"][0].clone();
        assert_eq!(refused["title"], Value::Null);
        assert_eq!(
            refused["reason"],
            "You cannot change this, or it does not exist."
        );
    }
    assert_eq!(admin.get("/admin/content").await.props()["total"], 1);
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn text_with_the_nul_character_is_refused_instead_of_failing(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    // Logged out, in a form and in the address.
    let login = visitor
        .post("/user/login", json!({ "name": "a\u{0}b", "password": "x" }))
        .await;
    assert_eq!(login.status, StatusCode::BAD_REQUEST);
    assert!(
        login
            .body
            .contains("Text cannot contain the NUL character.")
    );
    let raw = Request::post("/user/password")
        .header("x-inertia", "true")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(r#"{"email":"a\u0000b@example.com"}"#))
        .unwrap();
    assert_eq!(visitor.send(raw).await.status, StatusCode::BAD_REQUEST);
    assert_eq!(
        admin.get("/admin/reports/logs?search=%00").await.status,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        admin.get("/admin/content-search?text=%00").await.status,
        StatusCode::BAD_REQUEST
    );
    let created = admin
        .post("/node/add/article", article("Has a \u{0} in it", None))
        .await;
    assert_eq!(created.status, StatusCode::BAD_REQUEST);
    // A backslash and letters that only look like the character are text.
    let backslash = admin
        .post("/node/add/article", article(r"Looks like \u0000", None))
        .await;
    assert_eq!(backslash.status, StatusCode::SEE_OTHER);
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn the_nul_character_is_refused_whichever_way_it_comes_in(db: PgPool) {
    let visitor = Client::site(&db).await;
    let json_as = |kind: &str, url: &str, body: &str| {
        Request::post(url.to_owned())
            .header("x-inertia", "true")
            .header(header::CONTENT_TYPE, kind.to_owned())
            .body(Body::from(body.to_owned()))
            .unwrap()
    };
    // Any case, and any type with the suffix, is JSON to the server.
    for kind in ["Application/JSON", "application/vnd.x+json"] {
        let request = json_as(kind, "/user/login", r#"{"name":"a\u0000b","password":"x"}"#);
        let reply = visitor.send(request).await;
        assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{kind}");
        assert_eq!(
            reply.props()["message"],
            "Text cannot contain the NUL character."
        );
    }
    // In the path, logged out. The site shows the error page for it.
    let reply = visitor.get("/node/add/%00").await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert_eq!(reply.props()["status"], 400);
    // The API answers in its own format.
    let request = Request::get("/api/v1/content/%00")
        .body(Body::empty())
        .unwrap();
    let reply = visitor.send(request).await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    let problem: Value = serde_json::from_str(&reply.body).unwrap();
    assert_eq!(problem["status"], 400);
    assert_eq!(problem["detail"], "Text cannot contain the NUL character.");
    let request = Request::post("/api/v1/content/article")
        .header(header::CONTENT_TYPE, "Application/JSON")
        .body(Body::from(r#"{"title":"a\u0000b"}"#))
        .unwrap();
    let reply = visitor.send(request).await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert!(reply.body.contains("\"detail\""));
    // In the text of an upload.
    let admin = visitor.log_in("admin").await;
    let reply = upload(&admin, "notes.txt", "alt\0text", b"hello").await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    let errors: Value = serde_json::from_str(&reply.body).unwrap();
    assert_eq!(
        errors["errors"]["alt"],
        "Text cannot contain the NUL character."
    );
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn an_old_failed_job_can_still_be_tried_again(db: PgPool) {
    let admin = Client::site(&db).await.log_in("admin").await;
    let mut first = 0;
    for _ in 0..101 {
        let id = sqlx::query_scalar!(
            "INSERT INTO jobs (kind, payload, attempts, max_attempts, last_error)
            VALUES ('unknown_kind', '{}', 5, 5, 'broken') RETURNING id"
        )
        .fetch_one(&db)
        .await
        .unwrap();
        // The first one is beyond the newest hundred that the page lists.
        first = if first == 0 { id } else { first };
    }
    let retried = admin
        .post(&format!("/admin/reports/jobs/{first}/retry"), json!({}))
        .await;
    assert_eq!(retried.status, StatusCode::SEE_OTHER);
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn a_failed_email_shows_who_and_what_and_cannot_be_retried(db: PgPool) {
    let admin = Client::site(&db).await.log_in("admin").await;
    let payload = json!({
        "to": "ann@example.com",
        "subject": "Reset your password",
        "text": "",
        "error": "no server",
    });
    let id = sqlx::query_scalar!(
        "INSERT INTO jobs (kind, payload, attempts, max_attempts, last_error)
        VALUES ('send_email', $1, 5, 5, 'no server') RETURNING id",
        payload
    )
    .fetch_one(&db)
    .await
    .unwrap();
    let props = admin.get("/admin/reports/status").await.props();
    let job = &props["failedJobs"][0];
    assert_eq!(job["label"], "Email");
    assert_eq!(
        job["details"],
        json!(["To: ann@example.com", "Subject: Reset your password"])
    );
    assert_eq!(job["retryable"], false);
    assert!(!props.to_string().contains("\"text\""));
    let retry = admin
        .post(&format!("/admin/reports/jobs/{id}/retry"), json!({}))
        .await;
    assert_eq!(retry.status, StatusCode::UNPROCESSABLE_ENTITY);
    let attempts = sqlx::query_scalar!("SELECT attempts FROM jobs WHERE id = $1", id)
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(attempts, 5);
    let delete = admin
        .post(&format!("/admin/reports/jobs/{id}/delete"), json!({}))
        .await;
    assert_eq!(delete.status, StatusCode::SEE_OTHER);
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn mistakes_are_explained_in_plain_sentences(db: PgPool) {
    let admin = Client::site(&db).await.log_in("admin").await;
    let errors = |reply: &Reply| reply.props()["errors"].clone();

    let role = json!({ "id": "anonymous", "label": "Again" });
    let reply = admin.post("/admin/roles", role).await;
    assert_eq!(errors(&reply)["id"], "A role with this ID already exists.");
    let role = json!({ "id": "Bad Role", "label": "Bad" });
    let reply = admin.post("/admin/roles", role).await;
    assert_eq!(
        errors(&reply)["id"],
        "Use lowercase letters, digits and underscores."
    );

    let reply = admin.post("/admin/roles/anonymous/delete", json!({})).await;
    assert_eq!(
        reply.props()["message"],
        "This role is built in, so it cannot be deleted or made an administrator."
    );

    // A whole number field refuses text, and says what to enter.
    let kind = json!({
        "id": "counted", "label": "Counted",
        "fields": [{ "name": "count", "label": "Count", "field_type": "integer" }],
    });
    admin.post("/admin/types", kind).await;
    let wrong = json!({
        "title": "Wrong", "state": "published", "alias": "",
        "fields": { "count": [{ "type": "text", "value": "many" }] },
    });
    let reply = admin.post("/node/add/counted", wrong).await;
    assert_eq!(errors(&reply)["fields.count"], "Enter a whole number.");

    // Saving old content again says so, with a full sentence.
    admin.post("/node/add/article", article("Old", None)).await;
    let id = admin.get("/hello").await.props()["node"]["id"].to_string();
    let edit = admin.get(&format!("/node/{id}/edit")).await.props();
    let stale = edit["node"]["revision"].as_i64().unwrap() + 100;
    let reply = admin
        .post(&format!("/node/{id}/edit"), article("Newer", Some(stale)))
        .await;
    assert_eq!(
        errors(&reply)["form"],
        "Someone else has changed this content since you opened it."
    );

    let token = json!({ "name": "t", "read_only": true, "days": 0 });
    let reply = admin.post("/user/account/tokens", token).await;
    assert_eq!(
        serde_json::from_str::<Value>(&reply.body).unwrap()["errors"]["name"],
        "Choose how long the token works."
    );
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn the_status_page_says_where_email_goes(db: PgPool) {
    let admin = Client::site(&db).await.log_in("admin").await;
    let status = admin.get("/admin/reports/status").await.props();
    let (severity, message) = check_message(&status, "Email");
    assert_eq!(severity, "warning");
    assert!(message.contains("only written to the log"), "{message}");

    let app = App::new(
        db.clone(),
        Arc::new(InMemory::new()),
        Assets::default(),
        true,
    )
    .unwrap()
    .with_mail(
        Mailer::smtp("smtps://user:secret@mail.example.com:465", "a@example.com").unwrap(),
        SITE_URL,
    );
    let visitor = Client {
        router: router(app),
        cookie: None,
    };
    let login = json!({ "name": "admin", "password": PASSWORD });
    let cookie = visitor.post("/user/login", login).await.cookie.unwrap();
    let admin = Client {
        router: visitor.router.clone(),
        cookie: cookie.split(';').next().map(str::to_owned),
    };
    let status = admin.get("/admin/reports/status").await;
    let (severity, message) = check_message(&status.props(), "Email");
    assert_eq!(severity, "fine");
    assert_eq!(message, "Email is sent through mail.example.com.");
    assert!(!status.body.contains("secret"));
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn only_themes_that_the_frontend_has_can_be_chosen(db: PgPool) {
    setup(&db, "admin", PASSWORD).await.unwrap();
    let dist = std::env::temp_dir().join(format!("drust-themes-{}", std::process::id()));
    std::fs::create_dir_all(dist.join(".vite")).unwrap();
    std::fs::create_dir_all(dist.join("assets")).unwrap();
    let manifest = r#"{"src/main.ts":{"file":"","css":["assets/main.css"]}}"#;
    std::fs::write(dist.join(".vite/manifest.json"), manifest).unwrap();
    std::fs::write(
        dist.join("assets/main.css"),
        ":root[data-theme=default]{--a:1}:root[data-theme=fjord]{--a:2}",
    )
    .unwrap();
    let assets = Assets::load(&dist).unwrap();
    std::fs::remove_dir_all(&dist).unwrap();
    let app = App::new(db.clone(), Arc::new(InMemory::new()), assets, true).unwrap();
    let visitor = Client {
        router: router(app),
        cookie: None,
    };
    let login = json!({ "name": "admin", "password": PASSWORD });
    let cookie = visitor.post("/user/login", login).await.cookie.unwrap();
    let admin = Client {
        router: visitor.router.clone(),
        cookie: cookie.split(';').next().map(str::to_owned),
    };

    let original = admin.get("/admin/site").await.props()["settings"].take();
    let with = |theme: &str| {
        let mut changed = original.clone();
        changed["theme"] = json!(theme);
        json!({ "original": original, "changed": changed })
    };
    let reply = admin.post("/admin/site", with("nonexistent")).await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(reply.props()["errors"]["theme"], "Choose a theme.");
    let reply = admin.post("/admin/site", with("fjord")).await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER);
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn the_focal_point_is_shown_as_it_was_entered(db: PgPool) {
    let admin = Client::site(&db).await.log_in("admin").await;
    let reply = upload(&admin, "fjord.png", "A fjord", &png(100, 50)).await;
    let id = serde_json::from_str::<Value>(&reply.body).unwrap()["id"].take();
    let page = format!("/admin/media/{id}");
    admin
        .post(
            &format!("{page}/focal-point"),
            json!({ "x": 0.9, "y": 0.1 }),
        )
        .await;
    let shown = admin.get(&page).await.props();
    assert_eq!(shown["item"]["focalPoint"], json!([0.9, 0.1]));
}

async fn user_id(admin: &Client, name: &str) -> i64 {
    let people = admin.get(&format!("/admin/people?q={name}")).await.props();
    let found = people["users"].as_array().unwrap();
    found.iter().find(|user| user["name"] == name).unwrap()["id"]
        .as_i64()
        .unwrap()
}

async fn count_rows(db: &PgPool, table: &'static str) -> i64 {
    sqlx::query_scalar(match table {
        "users" => "SELECT count(*) FROM users",
        _ => "SELECT count(*) FROM entity WHERE entity_type = 'node'",
    })
    .fetch_one(db)
    .await
    .unwrap()
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn an_administrator_chooses_what_happens_to_content_when_deleting_an_account(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    person(&db, "ann", "ann@example.com").await;
    person(&db, "bob", "bob@example.com").await;
    let (ann, bob) = (user_id(&admin, "ann").await, user_id(&admin, "bob").await);
    for owner in [ann, bob] {
        sqlx::query(
            "INSERT INTO entity (entity_type, bundle, owner_id) VALUES ('node', 'article', $1)",
        )
        .bind(owner)
        .execute(&db)
        .await
        .unwrap();
    }
    assert_eq!(
        admin.get(&format!("/admin/people/{ann}")).await.props()["owned"],
        1
    );

    // There is no default: without a choice nothing is deleted.
    let none = admin
        .post(&format!("/admin/people/{ann}/delete"), json!({}))
        .await;
    assert!(none.status.is_client_error());
    assert_eq!(count_rows(&db, "users").await, 3);

    let keep = admin
        .post(
            &format!("/admin/people/{ann}/delete"),
            json!({ "content": "keep" }),
        )
        .await;
    assert_eq!(keep.status, StatusCode::SEE_OTHER);
    assert_eq!(
        (
            count_rows(&db, "users").await,
            count_rows(&db, "node").await
        ),
        (2, 2)
    );

    let all = admin
        .post(
            &format!("/admin/people/{bob}/delete"),
            json!({ "content": "delete" }),
        )
        .await;
    assert_eq!(all.status, StatusCode::SEE_OTHER);
    assert_eq!(
        (
            count_rows(&db, "users").await,
            count_rows(&db, "node").await
        ),
        (1, 1)
    );
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn administrators_cannot_delete_themselves_or_accounts_that_do_not_exist(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    let me = user_id(&admin, "admin").await;
    let reply = admin
        .post(
            &format!("/admin/people/{me}/delete"),
            json!({ "content": "keep" }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    let missing = admin
        .post("/admin/people/99999/delete", json!({ "content": "keep" }))
        .await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
    assert_eq!(count_rows(&db, "users").await, 1);
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn the_last_administrator_cannot_be_deleted_by_another_manager(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    person_with(&db, &admin, "manager", &["administer users"]).await;
    let manager = visitor.log_in("manager").await;
    let me = user_id(&admin, "admin").await;
    let reply = manager
        .post(
            &format!("/admin/people/{me}/delete"),
            json!({ "content": "keep" }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(reply.props()["errors"]["delete"].is_string());
    assert_eq!(count_rows(&db, "users").await, 2);
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn people_close_their_own_account_only_with_the_permission_and_their_password(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    person(&db, "ann", "ann@example.com").await;
    let ann = visitor.log_in("ann").await;
    assert_eq!(ann.get("/user/account").await.props()["canClose"], false);
    let refused = ann
        .post("/user/account/close", json!({ "password": PASSWORD }))
        .await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);

    person_with(&db, &admin, "leaver", &["cancel own account"]).await;
    let leaver = visitor.log_in("leaver").await;
    assert_eq!(leaver.get("/user/account").await.props()["canClose"], true);
    let wrong = leaver
        .post(
            "/user/account/close",
            json!({ "password": "not my password" }),
        )
        .await;
    assert_eq!(wrong.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(wrong.props()["errors"]["password"].is_string());
    assert_eq!(count_rows(&db, "users").await, 3);

    let done = leaver
        .post("/user/account/close", json!({ "password": PASSWORD }))
        .await;
    assert_eq!(done.status, StatusCode::SEE_OTHER);
    assert_eq!(count_rows(&db, "users").await, 2);
    // The session ended with the account.
    assert_eq!(
        leaver.get("/user/account").await.status,
        StatusCode::FORBIDDEN
    );
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn the_people_list_is_searched_and_paged(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    for number in 0..55 {
        let name = format!("person{number:02}");
        person(&db, &name, &format!("{name}@example.com")).await;
    }
    let first = admin.get("/admin/people").await.props();
    assert_eq!(first["users"].as_array().unwrap().len(), 50);
    assert_eq!(
        (first["total"].as_i64(), first["pages"].as_i64()),
        (Some(56), Some(2))
    );
    let second = admin.get("/admin/people?page=2").await.props();
    assert_eq!(second["users"].as_array().unwrap().len(), 6);
    let found = admin.get("/admin/people?q=PERSON07").await.props();
    assert_eq!(found["users"].as_array().unwrap().len(), 1);
    assert_eq!(found["search"], "PERSON07");
    let none = admin.get("/admin/people?page=-4&q=nobody").await.props();
    assert_eq!(none["users"].as_array().unwrap().len(), 0);
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn profile_fields_are_shown_read_only_to_those_with_the_permission(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    person(&db, "ada", "ada@example.com").await;
    let page = admin.get("/admin/people/settings").await.props();
    let changed = json!({ "registration": "admins_only", "fields": [
        { "name": "bio", "label": "About you", "field_type": "text" }
    ] });
    admin
        .post(
            "/admin/people/settings",
            json!({ "original": page["settings"], "changed": changed }),
        )
        .await;
    let ada = visitor.log_in("ada").await;
    let fields = json!({ "bio": [{ "type": "text", "value": "Hello" }] });
    ada.post("/user/account/profile", json!({ "fields": fields }))
        .await;
    let id = user_id(&admin, "ada").await;
    let seen = admin.get(&format!("/admin/people/{id}")).await.props();
    assert_eq!(seen["profile"]["fields"][0]["values"][0], "Hello");

    // Managing people is not enough to read what they wrote about themselves.
    person_with(&db, &admin, "manager", &["administer users"]).await;
    let manager = visitor.log_in("manager").await;
    let seen = manager.get(&format!("/admin/people/{id}")).await.props();
    assert!(seen["profile"].is_null());
    person_with(
        &db,
        &admin,
        "reader",
        &["administer users", "view people's profiles"],
    )
    .await;
    let reader = visitor.log_in("reader").await;
    let seen = reader.get(&format!("/admin/people/{id}")).await.props();
    assert_eq!(seen["profile"]["fields"][0]["label"], "About you");
    assert_eq!(
        ada.get(&format!("/admin/people/{id}")).await.status,
        StatusCode::FORBIDDEN
    );
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn a_saved_profile_field_cannot_change_its_type_in_the_settings_form(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    let page = admin.get("/admin/people/settings").await.props();
    let with = |field_type: &str| {
        json!({ "registration": "admins_only", "fields": [
        { "name": "bio", "label": "About you", "field_type": field_type }
    ] })
    };
    admin
        .post(
            "/admin/people/settings",
            json!({ "original": page["settings"], "changed": with("text") }),
        )
        .await;
    let page = admin.get("/admin/people/settings").await.props();
    let reply = admin
        .post(
            "/admin/people/settings",
            json!({ "original": page["settings"], "changed": with("integer") }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(reply.props()["errors"]["fields.0.field_type"].is_string());
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn people_waiting_for_approval_are_listed_on_every_page_and_search(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    for number in 0..55 {
        let name = format!("person{number:02}");
        person(&db, &name, &format!("{name}@example.com")).await;
    }
    sqlx::query("INSERT INTO users (name, password_hash, signup) VALUES ('zoe', 'x', 'pending')")
        .execute(&db)
        .await
        .unwrap();
    for url in [
        "/admin/people",
        "/admin/people?page=1",
        "/admin/people?q=person07",
    ] {
        let props = admin.get(url).await.props();
        assert_eq!(props["waiting"][0]["name"], "zoe", "{url}");
        assert_eq!(props["waitingTotal"], 1);
    }
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn a_refused_change_keeps_the_search_and_page_of_the_list(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    person(&db, "ada", "ada@example.com").await;
    person(&db, "bob", "bob@example.com").await;
    let ada = user_id(&admin, "ada").await;
    let refused = admin
        .post(
            &format!("/admin/people/{ada}?q=a%20d&page=1"),
            json!({ "email": "bob@example.com" }),
        )
        .await;
    assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(refused.props()["search"], "a d");
    let done = admin
        .post(
            &format!("/admin/people/{ada}?q=a%20d&page=1"),
            json!({ "active": true }),
        )
        .await;
    assert_eq!(
        done.location.as_deref(),
        Some("/admin/people?q=a%20d&page=1")
    );
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn removing_an_answered_profile_field_is_confirmed_and_deletes_the_answers(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    person(&db, "ada", "ada@example.com").await;
    let with = |fields: Value| json!({ "registration": "admins_only", "fields": fields });
    let bio = json!([{ "name": "bio", "label": "About you", "field_type": "text" }]);
    let page = admin.get("/admin/people/settings").await.props();
    admin
        .post(
            "/admin/people/settings",
            json!({ "original": page["settings"], "changed": with(bio) }),
        )
        .await;
    let ada = visitor.log_in("ada").await;
    let answer = json!({ "bio": [{ "type": "text", "value": "Hello" }] });
    ada.post("/user/account/profile", json!({ "fields": answer }))
        .await;

    let page = admin.get("/admin/people/settings").await.props();
    assert_eq!(page["answers"]["bio"], 1);
    let unconfirmed = admin
        .post(
            "/admin/people/settings",
            json!({ "original": page["settings"], "changed": with(json!([])) }),
        )
        .await;
    assert_eq!(unconfirmed.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(unconfirmed.props()["errors"]["form"].is_string());

    let confirmed = admin
        .post(
            "/admin/people/settings",
            json!({ "original": page["settings"], "changed": with(json!([])), "remove": ["bio"] }),
        )
        .await;
    assert_eq!(confirmed.status, StatusCode::SEE_OTHER);
    // The field comes back with another type, and nothing of the old one is left.
    let page = admin.get("/admin/people/settings").await.props();
    let number = json!([{ "name": "bio", "label": "About you", "field_type": "integer" }]);
    admin
        .post(
            "/admin/people/settings",
            json!({ "original": page["settings"], "changed": with(number) }),
        )
        .await;
    let account = ada.get("/user/account").await.props();
    assert_eq!(account["profile"]["values"], json!({}));
}

fn found(reply: &Reply) -> Vec<String> {
    let props = reply.props();
    props["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|result| result["title"].as_str().unwrap().to_owned())
        .collect()
}

fn searchable(title: &str, state: &str, body: &str) -> Value {
    json!({
        "title": title, "state": state, "alias": "",
        "fields": { "body": [{ "type": "html", "value": format!("<p>{body}</p>") }] },
    })
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn the_search_page_shows_only_published_content_with_marked_words(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    for (title, state, body) in [
        (
            "Public lighthouse",
            "published",
            "A tall lighthouse by the sea",
        ),
        ("Secret lighthouse", "draft", "A hidden lighthouse plan"),
    ] {
        let reply = admin
            .post("/node/add/article", searchable(title, state, body))
            .await;
        assert_eq!(reply.status, StatusCode::SEE_OTHER, "{}", reply.body);
    }
    // An administrator can open the draft, and still does not find it here: the
    // results are the same for everyone, so that counts agree.
    for client in [&visitor, &admin] {
        let reply = client.get("/search?q=lighthouse").await;
        assert_eq!(reply.status, StatusCode::OK);
        assert_eq!(found(&reply), ["Public lighthouse"]);
        let props = reply.props();
        assert_eq!(props["total"], 1);
        assert!(
            props["results"][0]["snippet"]
                .as_str()
                .unwrap()
                .contains("<mark>lighthouse</mark>")
        );
    }
    let empty = visitor.get("/search").await;
    assert_eq!(empty.props()["searched"], false);
    assert_eq!(
        found(&visitor.get("/search?q=nothingmatches").await).len(),
        0
    );
    // Words with markup are shown as words.
    let props = visitor.get("/search?q=%3Cscript%3E").await.props();
    assert_eq!(props["q"], "<script>");
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn the_search_page_needs_the_permission_to_view_content(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    admin
        .post(
            "/node/add/article",
            searchable("Open", "published", "words"),
        )
        .await;
    assert_eq!(visitor.get("/search?q=words").await.status, StatusCode::OK);
    let revoke = json!({ "role": "anonymous", "permission": "access content", "granted": false });
    admin.post("/admin/permissions", revoke).await;
    assert_eq!(
        visitor.get("/search?q=words").await.status,
        StatusCode::FORBIDDEN
    );
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn search_pages_are_kept_apart_by_what_was_searched_for(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    for (title, body) in [("Cats", "about cats"), ("Dogs", "about dogs")] {
        admin
            .post("/node/add/article", searchable(title, "published", body))
            .await;
    }
    assert_eq!(found(&visitor.get("/search?q=cats").await), ["Cats"]);
    assert_eq!(found(&visitor.get("/search?q=dogs").await), ["Dogs"]);
    assert_eq!(found(&visitor.get("/search?q=cats").await), ["Cats"]);
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn views_with_exposed_filters_keep_the_values_in_the_address(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    for (title, body) in [("Alpha story", "tide"), ("Beta story", "moon")] {
        admin
            .post("/node/add/article", searchable(title, "published", body))
            .await;
    }
    let view = json!({
        "id": "stories", "label": "Stories", "path": "/stories", "permission": null,
        "content_type": "article", "filters": [],
        "sort": { "by": "title", "descending": false }, "page_size": 10,
        "exposed": [{ "key": "q", "label": "Search", "kind": { "type": "keywords" } }],
    });
    let reply = admin
        .post("/admin/views", json!({ "original": null, "changed": view }))
        .await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER, "{}", reply.body);

    let titles = |reply: &Reply| -> Vec<String> {
        reply.props()["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|node| node["title"].as_str().unwrap().to_owned())
            .collect()
    };
    let all = visitor.get("/stories").await;
    assert_eq!(titles(&all), ["Alpha story", "Beta story"]);
    assert_eq!(all.props()["controls"][0]["key"], "q");
    let chosen = visitor.get("/stories?q=moon").await;
    assert_eq!(titles(&chosen), ["Beta story"]);
    assert_eq!(chosen.props()["controls"][0]["value"], "moon");
    // Nothing that fits means no filter, and not an error.
    assert_eq!(visitor.get("/stories?q=%20").await.status, StatusCode::OK);
    assert_eq!(titles(&visitor.get("/stories?q=%20").await).len(), 2);
    assert_eq!(
        titles(&visitor.get("/stories?q=moon").await),
        ["Beta story"]
    );
    // A draft is not found by the filter.
    admin
        .post(
            "/node/add/article",
            searchable("Gamma story", "draft", "moon"),
        )
        .await;
    assert_eq!(
        titles(&visitor.get("/stories?q=moon").await),
        ["Beta story"]
    );
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn a_view_with_a_value_filter_is_cached_for_each_choice(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    article_with_new_fields(&admin).await;
    for (title, size) in [("Small one", "small"), ("Large one", "large")] {
        let mut node = article(title, None);
        node["alias"] = json!("");
        node["fields"] = json!({ "size": [{ "type": "text", "value": size }] });
        let reply = admin.post("/node/add/article", node).await;
        assert_eq!(reply.status, StatusCode::SEE_OTHER, "{}", reply.body);
    }
    let view = json!({
        "id": "sizes", "label": "Sizes", "path": "/sizes", "permission": null,
        "content_type": "article", "filters": [],
        "sort": { "by": "title", "descending": false }, "page_size": 10,
        "exposed": [{ "key": "size", "label": "Size", "kind": { "type": "equals", "field": "size" } }],
    });
    let reply = admin
        .post("/admin/views", json!({ "original": null, "changed": view }))
        .await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER, "{}", reply.body);
    let count = |reply: Reply| reply.props()["nodes"].as_array().unwrap().len();
    assert_eq!(count(visitor.get("/sizes").await), 2);
    assert_eq!(count(visitor.get("/sizes?size=large").await), 1);
    assert_eq!(count(visitor.get("/sizes?size=small").await), 1);
    // Another order of the same values is the same page.
    assert_eq!(count(visitor.get("/sizes?size=large&x=1").await), 1);
    assert_eq!(count(visitor.get("/sizes?x=1&size=large").await), 1);
    assert_eq!(count(visitor.get("/sizes").await), 2);
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn the_search_path_cannot_be_taken_by_content_or_a_view(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    let mut node = article("Mine", None);
    node["alias"] = json!("/search");
    assert_eq!(
        admin.post("/node/add/article", node).await.status,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let view = json!({
        "id": "mine", "label": "Mine", "path": "/search", "permission": null,
        "content_type": "article", "filters": [],
        "sort": { "by": "title", "descending": false }, "page_size": 10,
    });
    let reply = admin
        .post("/admin/views", json!({ "original": null, "changed": view }))
        .await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn words_that_say_nothing_get_a_message_and_not_an_empty_page(db: PgPool) {
    let visitor = Client::site(&db).await;
    let props = visitor.get("/search?q=%26%7C!").await.props();
    assert_eq!(props["nothing_to_search"], true);
    let props = visitor.get("/search?q=missing").await.props();
    assert_eq!(props["nothing_to_search"], false);
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn values_that_a_page_does_not_read_do_not_make_copies_in_the_cache(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    article_with_new_fields(&admin).await;
    let mut node = article("Original", None);
    node["alias"] = json!("");
    node["fields"] = json!({ "size": [{ "type": "text", "value": "large" }] });
    admin.post("/node/add/article", node).await;
    let view = json!({
        "id": "sizes", "label": "Sizes", "path": "/sizes", "permission": null,
        "content_type": "article", "filters": [],
        "sort": { "by": "title", "descending": false }, "page_size": 10,
        "exposed": [{ "key": "size", "label": "Size", "kind": { "type": "equals", "field": "size" } }],
    });
    admin
        .post("/admin/views", json!({ "original": null, "changed": view }))
        .await;
    let title = |reply: Reply| {
        reply.props()["nodes"][0]["title"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    // The first visits fill the cache, or not.
    for url in ["/sizes?size=large", "/sizes?size=large&junk=1"] {
        assert_eq!(title(visitor.get(url).await), "Original");
    }
    // Changed behind the cache's back, which only a kept copy does not show.
    sqlx::query("UPDATE revision_translation SET title = 'Changed'")
        .execute(&db)
        .await
        .unwrap();
    assert_eq!(title(visitor.get("/sizes?size=large").await), "Original");
    assert_eq!(
        title(visitor.get("/sizes?size=large&junk=1").await),
        "Changed"
    );
}

/// A moderated article that is live, with a newer draft that waits.
async fn live_with_draft(db: &PgPool) -> (Client, Client, Client, String) {
    let (visitor, admin, ada) = moderated_site(db).await;
    admin.post("/node/add/article", article("Live", None)).await;
    let page = admin.get("/hello").await.props();
    let id = page["node"]["id"].to_string();
    let mut draft = article("Secret draft", page["moderation"]["revision"].as_i64());
    draft["state"] = json!("draft");
    ada.post(&format!("/node/{id}/edit"), draft).await;
    (visitor, admin, ada, id)
}

async fn preview_link(editor: &Client, id: &str, days: i64) -> String {
    let reply = editor
        .post(
            &format!("/node/{id}/preview-links"),
            json!({ "days": days }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK);
    let link = reply.props()["newLink"].as_str().unwrap().to_owned();
    link.strip_prefix("http://localhost").unwrap().to_owned()
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn a_preview_link_shows_the_draft_to_anyone_and_is_kept_out_of_search(db: PgPool) {
    let (visitor, _, ada, id) = live_with_draft(&db).await;
    let url = preview_link(&ada, &id, 7).await;
    let shown = visitor.get(&url).await;
    assert_eq!(shown.status, StatusCode::OK);
    assert_eq!(shown.props()["node"]["title"], "Secret draft");
    assert_eq!(shown.props()["canEdit"], false);
    assert!(shown.props()["preview"]["notice"].is_string());
    let header = |name: &str| {
        shown
            .headers
            .get(name)
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned()
    };
    assert!(header("x-robots-tag").contains("noindex"));
    assert_eq!(header("cache-control"), "private, no-store");
    assert_eq!(header("referrer-policy"), "no-referrer");
    // The real page still shows what is live.
    assert_eq!(visitor.get("/hello").await.props()["node"]["title"], "Live");
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn only_a_hash_of_the_preview_token_is_stored(db: PgPool) {
    let (_, _, ada, id) = live_with_draft(&db).await;
    let url = preview_link(&ada, &id, 7).await;
    let token = url.rsplit('/').next().unwrap();
    let found: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM preview_link WHERE token_hash = convert_to($1, 'UTF8')",
    )
    .bind(token)
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(found, 0);
    let stored: i64 = sqlx::query_scalar("SELECT count(*) FROM preview_link")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(stored, 1);
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn revoked_expired_and_unknown_preview_links_look_the_same(db: PgPool) {
    let (visitor, _, ada, id) = live_with_draft(&db).await;
    let revoked = preview_link(&ada, &id, 7).await;
    let expired = preview_link(&ada, &id, 7).await;
    sqlx::query("UPDATE preview_link SET expires_at = now() - interval '1 hour' WHERE id = (SELECT max(id) FROM preview_link)")
        .execute(&db)
        .await
        .unwrap();
    let links = ada.get(&format!("/node/{id}/schedule")).await.props()["links"].clone();
    let first = links[0]["id"].clone();
    assert_eq!(
        ada.post(
            &format!("/node/{id}/preview-links/{first}/revoke"),
            json!({})
        )
        .await
        .status,
        StatusCode::SEE_OTHER
    );
    let unknown = visitor.get("/preview/nothing").await;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND);
    for url in [revoked, expired] {
        let reply = visitor.get(&url).await;
        assert_eq!(reply.status, unknown.status);
        assert_eq!(reply.props()["component"], unknown.props()["component"]);
    }
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn people_who_cannot_edit_cannot_make_preview_links_or_schedules(db: PgPool) {
    let (visitor, _, _, id) = live_with_draft(&db).await;
    User::create(&db, "member", PASSWORD, &[]).await.unwrap();
    let member = visitor.log_in("member").await;
    for client in [&visitor, &member] {
        for (url, body) in [
            (format!("/node/{id}/preview-links"), json!({ "days": 7 })),
            (
                format!("/node/{id}/schedule"),
                json!({ "revision": 1, "transition": "publish", "runAt": 1_900_000_000_i64 }),
            ),
        ] {
            assert_eq!(client.post(&url, body).await.status, StatusCode::FORBIDDEN);
        }
        assert_eq!(
            client.get(&format!("/node/{id}/schedule")).await.status,
            StatusCode::FORBIDDEN
        );
    }
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn a_preview_of_unsaved_changes_saves_nothing(db: PgPool) {
    let (_, admin, _, id) = live_with_draft(&db).await;
    let before: i64 = sqlx::query_scalar("SELECT count(*) FROM revision")
        .fetch_one(&db)
        .await
        .unwrap();
    let data = article("Only a preview", None).to_string();
    let reply = admin
        .post_form(&format!("/node/{id}/preview"), &[("data", &data)])
        .await;
    assert_eq!(reply.status, StatusCode::OK);
    assert!(reply.body.contains("Only a preview"));
    assert_eq!(
        reply.headers.get("cache-control").unwrap(),
        "private, no-store"
    );
    assert!(reply.headers.get("x-robots-tag").is_some());
    let new = admin
        .post_form("/node/add/article/preview", &[("data", &data)])
        .await;
    assert_eq!(new.status, StatusCode::OK);
    let after: i64 = sqlx::query_scalar("SELECT count(*) FROM revision")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(before, after);
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn an_unsaved_preview_needs_the_right_to_edit(db: PgPool) {
    let (visitor, _, _, id) = live_with_draft(&db).await;
    let data = article("Nope", None).to_string();
    for url in [
        format!("/node/{id}/preview"),
        "/node/add/article/preview".to_owned(),
    ] {
        let reply = visitor.post_form(&url, &[("data", &data)]).await;
        assert_eq!(reply.status, StatusCode::FORBIDDEN, "{url}");
    }
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn two_versions_can_be_compared_on_the_history_page(db: PgPool) {
    let (visitor, admin, _, id) = live_with_draft(&db).await;
    let history = admin.get(&format!("/node/{id}/history")).await.props();
    let revisions = history["revisions"].as_array().unwrap();
    let (newer, older) = (&revisions[0]["id"], &revisions[1]["id"]);
    let page = admin
        .get(&format!("/node/{id}/compare?from={older}&to={newer}"))
        .await
        .props();
    let title = page["diffs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|diff| diff["name"] == "title")
        .unwrap();
    assert_eq!(title["changed"], true);
    assert!(
        title["lines"]
            .as_array()
            .unwrap()
            .iter()
            .any(|line| line["kind"] == "added" && line["text"] == "Secret draft")
    );
    // Visitors cannot look at the history, so they cannot compare either.
    assert_eq!(
        visitor.get(&format!("/node/{id}/compare")).await.status,
        StatusCode::FORBIDDEN
    );
    // A version that is not one of this page's cannot be compared.
    assert_eq!(
        admin
            .get(&format!("/node/{id}/compare?from={older}&to=999999"))
            .await
            .status,
        StatusCode::NOT_FOUND
    );
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn a_scheduled_change_is_made_by_the_task_and_shown_on_the_page(db: PgPool) {
    setup(&db, "admin", PASSWORD).await.unwrap();
    let app = App::new(
        db.clone(),
        Arc::new(InMemory::new()),
        Assets::default(),
        true,
    )
    .unwrap();
    let visitor = Client {
        router: router(app.clone()),
        cookie: None,
    };
    let admin = visitor.log_in("admin").await;
    let mut hidden = article("Later", None);
    hidden["state"] = json!("draft");
    admin.post("/node/add/article", hidden).await;
    let page = admin.get("/hello").await.props();
    let id = page["node"]["id"].to_string();
    let form = admin.get(&format!("/node/{id}/edit")).await.props();
    let revision = form["node"]["revision"].clone();
    let past = admin
        .post(
            &format!("/node/{id}/schedule"),
            json!({ "revision": revision, "transition": "published", "runAt": 1000 }),
        )
        .await;
    assert_eq!(past.status, StatusCode::UNPROCESSABLE_ENTITY);
    let soon = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
        + 3600;
    let made = admin
        .post(
            &format!("/node/{id}/schedule"),
            json!({ "revision": revision, "transition": "published", "runAt": soon }),
        )
        .await;
    assert_eq!(made.status, StatusCode::SEE_OTHER);
    let listed = admin.get(&format!("/node/{id}/schedule")).await.props();
    assert_eq!(listed["schedules"][0]["state"], "waiting");
    // The content list shows when it is due.
    let list = admin.get("/admin/content").await.props();
    assert_eq!(list["nodes"][0]["scheduled"], soon);
    assert_eq!(visitor.get("/hello").await.status, StatusCode::FORBIDDEN);

    sqlx::query("UPDATE scheduled_transition SET run_at = now() - interval '1 minute'")
        .execute(&db)
        .await
        .unwrap();
    let mut system = drust_system::System::new(db.clone());
    for task in app.modules().scheduled_tasks() {
        system.add_task(task);
    }
    system.tick().await.unwrap();
    assert_eq!(visitor.get("/hello").await.status, StatusCode::OK);
    let listed = admin.get(&format!("/node/{id}/schedule")).await.props();
    assert_eq!(listed["schedules"][0]["state"], "done");
    let list = admin.get("/admin/content").await.props();
    assert!(list["nodes"][0]["scheduled"].is_null());
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn a_waiting_schedule_can_be_cancelled(db: PgPool) {
    let (_, admin, _, id) = live_with_draft(&db).await;
    let form = admin.get(&format!("/node/{id}/edit")).await.props();
    let soon = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
        + 86_400;
    let made = admin
        .post(
            &format!("/node/{id}/schedule"),
            json!({ "revision": form["node"]["revision"], "transition": "publish", "runAt": soon }),
        )
        .await;
    assert_eq!(
        made.status,
        StatusCode::SEE_OTHER,
        "{:?}",
        made.props()["errors"]
    );
    let listed = admin.get(&format!("/node/{id}/schedule")).await.props();
    let schedule = listed["schedules"][0]["id"].clone();
    admin
        .post(&format!("/node/{id}/schedule/{schedule}/cancel"), json!({}))
        .await;
    let listed = admin.get(&format!("/node/{id}/schedule")).await.props();
    assert_eq!(listed["schedules"], json!([]));
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn the_history_of_an_anonymous_visitor_does_not_count_versions_a_transition_would_show(
    db: PgPool,
) {
    let (visitor, admin, _ada) = moderated_site(&db).await;
    admin.post("/node/add/article", article("Busy", None)).await;
    let page = admin.get("/hello").await.props();
    let id = page["node"]["id"].clone();
    let change_state = |state: &'static str| {
        let admin = &admin;
        let id = id.clone();
        async move {
            let page = admin.get("/hello").await.props();
            let body = json!({ "state": state, "revision": page["moderation"]["revision"] });
            admin.post(&format!("/node/{id}/state"), body).await
        }
    };
    change_state("archived").await;
    // An archived page is not at its address for others, so go by the ID.
    let node = format!("/node/{id}");
    let form = admin.get(&format!("{node}/edit")).await.props();
    let mut again = article("Busy", form["node"]["revision"].as_i64());
    again["state"] = json!("published");
    admin.post(&format!("{node}/edit"), again).await;
    for index in 0..48 {
        let form = admin.get(&format!("{node}/edit")).await.props();
        let revision = form["node"]["revision"].as_i64();
        admin
            .post(
                &format!("{node}/edit"),
                article(&format!("Busy {index}"), revision),
            )
            .await;
    }
    for permission in ["view all revisions", "use editorial transition restore"] {
        let grant = json!({ "role": "anonymous", "permission": permission, "granted": true });
        admin.post("/admin/permissions", grant).await;
    }
    let history = visitor.get(&format!("{node}/history")).await.props();
    assert_eq!(history["revisions"].as_array().unwrap().len(), 50);
    // The archived version is not theirs to see, nor to count.
    assert_eq!(history["pages"], 1);
    let all = admin.get(&format!("{node}/history?page=2")).await.props();
    assert_eq!(all["revisions"].as_array().unwrap().len(), 1);
}

/// Collects what tracing writes.
#[derive(Clone, Default)]
struct Captured(Arc<std::sync::Mutex<Vec<u8>>>);

impl std::io::Write for Captured {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Captured {
    type Writer = Captured;
    fn make_writer(&'a self) -> Captured {
        self.clone()
    }
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn a_preview_request_logs_no_token_at_any_level(db: PgPool) {
    let (visitor, _, ada, id) = live_with_draft(&db).await;
    let url = preview_link(&ada, &id, 7).await;
    let token = url.rsplit('/').next().unwrap().to_owned();
    let captured = Captured::default();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_writer(captured.clone())
        .finish();
    let guard = tracing::subscriber::set_default(subscriber);
    assert_eq!(visitor.get(&url).await.status, StatusCode::OK);
    assert_eq!(
        visitor.get("/preview/not-a-real-token").await.status,
        StatusCode::NOT_FOUND
    );
    // The API has a preview of its own, and the token is as private there.
    let api = format!("/api/v1/preview/{token}");
    assert_eq!(visitor.get(&api).await.status, StatusCode::OK);
    drop(guard);
    let log = String::from_utf8(captured.0.lock().unwrap().clone()).unwrap();
    assert!(log.contains("/preview/[token]"), "{log}");
    assert!(log.contains("/api/v1/preview/[token]"), "{log}");
    assert!(!log.contains(&token), "{log}");
    assert!(!log.contains("not-a-real-token"), "{log}");
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn open_preview_sends_the_editor_to_the_frontend_with_a_link_for_an_hour(db: PgPool) {
    let (visitor, _, ada, id) = live_with_draft(&db).await;
    // Without an address for the type there is nothing to open.
    assert_eq!(
        ada.post(&format!("/node/{id}/open-preview"), json!({}))
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        ada.get(&format!("/node/{id}/schedule")).await.props()["canOpenPreview"],
        false
    );
    sqlx::query(
        "UPDATE config SET data = jsonb_set(data, '{preview_url}',
            '\"https://front.example/preview/{token}?path={path}\"')
        WHERE name = 'content_type.article'",
    )
    .execute(&db)
    .await
    .unwrap();
    assert_eq!(
        ada.get(&format!("/node/{id}/schedule")).await.props()["canOpenPreview"],
        true
    );
    let reply = ada
        .post(&format!("/node/{id}/open-preview"), json!({}))
        .await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER);
    let location = reply.headers.get("location").unwrap().to_str().unwrap();
    let rest = location
        .strip_prefix("https://front.example/preview/")
        .unwrap();
    let (token, path) = rest.split_once("?path=").unwrap();
    assert_eq!(path, "hello");
    assert_eq!(
        reply.headers.get("cache-control").unwrap(),
        "private, no-store"
    );
    // The token works, for one hour, as a link for the frontend.
    let (kind, hours): (String, f64) = sqlx::query_as(
        "SELECT kind, (extract(epoch FROM expires_at - created_at) / 3600)::float8 FROM preview_link",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(kind, "headless");
    assert!((hours - 1.0).abs() < 0.01);
    assert_eq!(
        visitor.get(&format!("/preview/{token}")).await.status,
        StatusCode::OK
    );
    // People who may not edit cannot open it.
    assert_eq!(
        visitor
            .post(&format!("/node/{id}/open-preview"), json!({}))
            .await
            .status,
        StatusCode::FORBIDDEN
    );
}
