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
use object_store::memory::InMemory;
use rustpal_auth::{NewUser, User};
use rustpal_mail::{Mailer, Outbox};
use rustpal_web::{App, Assets, Renderer, setup};
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

const PASSWORD: &str = "correct horse";
const SITE_URL: &str = "https://site.example";

fn router(app: App) -> Router {
    let peer = SocketAddr::from(([192, 0, 2, 1], 1000));
    app.router(Path::new("none")).layer(MockConnectInfo(peer))
}

struct Client {
    router: Router,
    cookie: Option<String>,
}

struct Reply {
    status: StatusCode,
    location: Option<String>,
    cookie: Option<String>,
    body: String,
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
        Reply {
            status: response.status(),
            location: text(header::LOCATION),
            cookie: text(header::SET_COOKIE),
            body: String::from_utf8(
                to_bytes(response.into_body(), usize::MAX)
                    .await
                    .unwrap()
                    .to_vec(),
            )
            .unwrap(),
        }
    }

    async fn get(&self, url: &str) -> Reply {
        let request = Request::get(url)
            .header("x-inertia", "true")
            .header("x-inertia-version", "");
        self.send(request.body(Body::empty()).unwrap()).await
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

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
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

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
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

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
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
        ] {
            assert_eq!(
                client.post(url, body).await.status,
                StatusCode::FORBIDDEN,
                "{url}"
            );
        }
    }
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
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

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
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
    let support = rustpal_auth::RoleId::new("support").unwrap();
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

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn closing_the_site_to_visitors_applies_to_cached_pages(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    assert_eq!(visitor.get("/").await.status, StatusCode::OK);
    let revoke = json!({ "role": "anonymous", "permission": "access content", "granted": false });
    admin.post("/admin/permissions", revoke).await;
    assert_eq!(visitor.get("/").await.status, StatusCode::FORBIDDEN);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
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

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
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

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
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

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn pages_work_while_the_renderer_is_down(db: PgPool) {
    let mut visitor = Client::site(&db).await;
    let app = App::new(db, Arc::new(InMemory::new()), Assets::default(), true).unwrap();
    let renderer = Renderer::new("http://127.0.0.1:1").unwrap();
    visitor.router = router(app.with_renderer(renderer));
    let page = html(&visitor, "/").await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains("data-page"));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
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

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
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

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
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

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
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

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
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

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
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

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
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

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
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

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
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

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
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

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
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
    admin.post(&format!("{item}/delete"), json!({})).await;
    assert_eq!(
        visitor.get("/hello").await.props()["fields"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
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
    admin.post(&format!("{manage}/delete"), json!({})).await;
    assert_eq!(body(visitor.get("/hello").await.props()), "<p>Look:</p>");
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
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

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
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

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn the_front_page_can_be_chosen(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    admin
        .post("/node/add/article", article("Welcome", None))
        .await;
    let node = admin.get("/hello").await.props()["node"].take();
    assert_eq!(visitor.get("/").await.props()["site"]["name"], "Rustpal");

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

/// Turns on moderation for articles, and adds someone who may only edit them.
async fn moderated_site(db: &PgPool) -> (Client, Client, Client) {
    let visitor = Client::site(db).await;
    let admin = visitor.log_in("admin").await;
    let url = "/admin/types/article";
    let original = admin.get(url).await.props()["type"].take();
    let mut changed = original.clone();
    changed["moderated"] = json!(true);
    admin
        .post(url, json!({ "original": original, "changed": changed }))
        .await;
    admin
        .post("/admin/roles", json!({ "id": "writer", "label": "Writer" }))
        .await;
    for permission in ["create article content", "edit any article content"] {
        let grant = json!({ "role": "writer", "permission": permission, "granted": true });
        admin.post("/admin/permissions", grant).await;
    }
    let writer = rustpal_auth::RoleId::new("writer").unwrap();
    User::create(db, "ada", PASSWORD, &[writer]).await.unwrap();
    let ada = visitor.log_in("ada").await;
    (visitor, admin, ada)
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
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
    assert_eq!(form["states"], json!(["draft", "review"]));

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

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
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
    for permission in ["publish content", "view any unpublished content"] {
        let grant = json!({ "role": "reviewer", "permission": permission, "granted": true });
        admin.post("/admin/permissions", grant).await;
    }
    let role = rustpal_auth::RoleId::new("reviewer").unwrap();
    User::create(&db, "grace", PASSWORD, &[role]).await.unwrap();
    let grace = visitor.log_in("grace").await;

    let page = grace.get(&url).await.props();
    assert_eq!(
        (&page["canEdit"], &page["moderation"]["changes"]),
        (&json!(false), &json!(["draft", "published"]))
    );
    let state = format!("/node/{}/state", page["node"]["id"]);
    let mut revision = page["moderation"]["revision"].clone();
    let back = json!({ "state": "draft", "revision": revision });
    assert_eq!(
        grace.post(&state, back.clone()).await.status,
        StatusCode::SEE_OTHER
    );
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

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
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
    // The work on the draft is not lost.
    assert_eq!(admin.get("/hello").await.props()["node"]["title"], "Draft");
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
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

    let list = admin.get("/admin/content?review=true").await.props();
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
        admin.get("/admin/content?review=true").await.props()["nodes"],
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

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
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

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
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

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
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

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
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

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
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

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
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

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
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

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn registering_needs_a_confirmed_email_address(db: PgPool) {
    let (visitor, outbox) = Client::site_with_mail(&db).await;
    set_registration(&db, "visitors").await;
    assert_eq!(
        visitor.get("/user/login").await.props()["canRegister"],
        true
    );
    assert_eq!(visitor.get("/user/register").await.status, StatusCode::OK);

    let form = json!({ "name": "eve", "email": "eve@example.com", "password": PASSWORD });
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
    assert_eq!(
        visitor.post("/user/login", login.clone()).await.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "opening the link does nothing"
    );
    let verified = visitor.post(&path, json!({})).await;
    assert_eq!(verified.props()["link"]["url"], "/user/login");
    assert_eq!(
        visitor.post("/user/login", login).await.status,
        StatusCode::SEE_OTHER
    );
    // The link only works once.
    assert_eq!(
        visitor.post(&path, json!({})).await.props()["heading"],
        "This link does not work"
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn registration_can_wait_for_an_administrators_approval(db: PgPool) {
    let (visitor, outbox) = Client::site_with_mail(&db).await;
    set_registration(&db, "visitors_with_approval").await;
    let form = json!({ "name": "eve", "email": "eve@example.com", "password": PASSWORD });
    visitor.post("/user/register", form).await;
    let login = json!({ "name": "eve", "password": PASSWORD });

    visitor
        .post(&link(&outbox, "eve@example.com").await, json!({}))
        .await;
    let waiting = visitor.post("/user/login", login.clone()).await;
    assert_eq!(
        waiting.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "not approved yet"
    );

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

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn an_address_that_has_an_account_is_not_revealed_by_registering(db: PgPool) {
    let (visitor, outbox) = Client::site_with_mail(&db).await;
    set_registration(&db, "visitors").await;
    person(&db, "ada", "ada@example.com").await;
    let fresh = json!({ "name": "eve", "email": "eve@example.com", "password": PASSWORD });
    let first = visitor.post("/user/register", fresh).await;
    let taken = json!({ "name": "bob", "email": "ADA@example.com", "password": PASSWORD });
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
    assert!(messages[1].to.eq_ignore_ascii_case("ada@example.com"));
    assert!(!messages[1].text.contains("/user/verify/"));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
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

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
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

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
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

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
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

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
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

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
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

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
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

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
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

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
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

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn registering_with_an_unconfirmed_address_sends_a_new_link(db: PgPool) {
    let (visitor, outbox) = Client::site_with_mail(&db).await;
    set_registration(&db, "visitors").await;
    let form = json!({ "name": "eve", "email": "eve@example.com", "password": PASSWORD });
    visitor.post("/user/register", form).await;
    let first = link(&outbox, "eve@example.com").await;
    let again = json!({ "name": "other", "email": "eve@example.com", "password": PASSWORD });
    visitor.post("/user/register", again).await;
    let messages = outbox.wait_for(2).await;
    assert_eq!(messages.len(), 2);
    let second = link(&outbox, "eve@example.com").await;
    assert_ne!(first, second);
    assert!(second.starts_with("/user/verify/"));

    let admin = visitor.log_in("admin").await;
    let people = admin.get("/admin/people").await.props();
    let eve = people["users"]
        .as_array()
        .unwrap()
        .iter()
        .find(|user| user["name"] == "eve")
        .unwrap();
    assert_eq!(eve["unverified"], true);
    assert_eq!(
        visitor.post(&second, json!({})).await.props()["heading"],
        "Your account is ready"
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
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
