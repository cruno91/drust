#![allow(clippy::unwrap_used)]

use std::{net::SocketAddr, path::Path, sync::Arc};

use axum::{
    Router,
    body::{Body, to_bytes},
    extract::connect_info::MockConnectInfo,
    http::{Method, Request, StatusCode, header},
};
use object_store::memory::InMemory;
use rustpal_mail::Mailer;
use rustpal_web::{App, Assets, setup};
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

const PASSWORD: &str = "correct horse";
const SITE_URL: &str = "https://site.example";

struct Client {
    router: Router,
    cookie: Option<String>,
}

struct Answer {
    status: StatusCode,
    location: Option<String>,
    content_type: Option<String>,
    body: String,
}

impl Answer {
    fn props(&self) -> Value {
        serde_json::from_str::<Value>(&self.body).unwrap()["props"].take()
    }
}

fn app(db: &PgPool) -> App {
    App::new(
        db.clone(),
        Arc::new(InMemory::new()),
        Assets::default(),
        true,
    )
    .unwrap()
    .with_mail(Mailer::memory().0, SITE_URL)
}

fn router(app: App) -> Router {
    let peer = SocketAddr::from(([192, 0, 2, 1], 1000));
    app.router(Path::new("none"))
        .unwrap()
        .layer(MockConnectInfo(peer))
}

impl Client {
    async fn site(db: &PgPool) -> Self {
        Self::with(db, app(db)).await
    }

    async fn with(db: &PgPool, app: App) -> Self {
        setup(db, "admin", PASSWORD).await.unwrap();
        Self {
            router: router(app),
            cookie: None,
        }
    }

    async fn log_in(&self, name: &str) -> Self {
        let body = json!({ "name": name, "password": PASSWORD });
        let cookie = self.post("/user/login", body).await.cookie_header;
        Self {
            router: self.router.clone(),
            cookie: Some(cookie),
        }
    }

    async fn request(&self, mut request: Request<Body>) -> (Answer, String) {
        if let Some(cookie) = &self.cookie {
            request
                .headers_mut()
                .insert(header::COOKIE, cookie.parse().unwrap());
        }
        let response = self.router.clone().oneshot(request).await.unwrap();
        let (parts, body) = response.into_parts();
        let bytes = to_bytes(body, usize::MAX).await.unwrap();
        let text = |name| {
            parts
                .headers
                .get(name)
                .map(|value| value.to_str().unwrap().to_owned())
        };
        let answer = Answer {
            status: parts.status,
            location: text(header::LOCATION),
            content_type: text(header::CONTENT_TYPE),
            body: String::from_utf8_lossy(&bytes).into_owned(),
        };
        (answer, text(header::SET_COOKIE).unwrap_or_default())
    }

    /// A page as the browser asks for it the first time.
    async fn html(&self, url: &str) -> Answer {
        let request = Request::get(url).header(header::HOST, "other.example");
        self.request(request.body(Body::empty()).unwrap()).await.0
    }

    async fn get(&self, url: &str) -> Answer {
        let request = Request::get(url)
            .header("x-inertia", "true")
            .header("x-inertia-version", "");
        self.request(request.body(Body::empty()).unwrap()).await.0
    }

    async fn post(&self, url: &str, body: Value) -> Posted {
        let request = Request::builder()
            .method(Method::POST)
            .uri(url)
            .header("x-inertia", "true")
            .header(header::CONTENT_TYPE, "application/json");
        let (answer, cookie) = self
            .request(request.body(Body::from(body.to_string())).unwrap())
            .await;
        Posted {
            cookie_header: cookie.split(';').next().unwrap().to_owned(),
            answer,
        }
    }
}

struct Posted {
    answer: Answer,
    cookie_header: String,
}

impl std::ops::Deref for Posted {
    type Target = Answer;
    fn deref(&self) -> &Answer {
        &self.answer
    }
}

fn article(title: &str, alias: &str, revision: Option<i64>) -> Value {
    json!({
        "title": title,
        "state": "published",
        "alias": alias,
        "fields": { "body": [{ "type": "html", "value": "<p>About this</p>" }] },
        "revision": revision,
    })
}

async fn node_id(client: &Client, path: &str) -> i64 {
    client.get(path).await.props()["node"]["id"]
        .as_i64()
        .unwrap()
}

/// Moves the node at `from` to the path `to`.
async fn move_node(admin: &Client, from: &str, to: &str) {
    let id = node_id(admin, from).await;
    let form = admin.get(&format!("/node/{id}/edit")).await.props();
    let revision = form["node"]["revision"].as_i64();
    let reply = admin
        .post(&format!("/node/{id}/edit"), article("Moved", to, revision))
        .await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER, "{}", reply.body);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn an_old_path_sends_visitors_to_the_new_one_for_good(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    admin
        .post("/node/add/article", article("First", "/first", None))
        .await;
    move_node(&admin, "/first", "/second").await;
    move_node(&admin, "/second", "/third").await;
    for old in ["/first", "/second"] {
        let reply = visitor.html(old).await;
        assert_eq!(reply.status, StatusCode::MOVED_PERMANENTLY, "{old}");
        assert_eq!(reply.location.as_deref(), Some("/third"));
    }
    assert_eq!(
        visitor.html("/nothing-here").await.status,
        StatusCode::NOT_FOUND
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn redirects_are_managed_by_people_with_the_permission(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    let form = json!({ "source": "/old", "target": "/new", "status": 302 });
    assert_eq!(
        visitor
            .post("/admin/config/redirects", form.clone())
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        visitor.get("/admin/config/redirects").await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        admin.post("/admin/config/redirects", form).await.status,
        StatusCode::SEE_OTHER
    );
    let reply = visitor.html("/old").await;
    assert_eq!(
        (reply.status, reply.location.as_deref()),
        (StatusCode::FOUND, Some("/new"))
    );
    let list = admin.get("/admin/config/redirects").await.props();
    assert_eq!(list["redirects"][0]["source"], "/old");

    let remove = json!({ "source": "/old" });
    assert_eq!(
        visitor
            .post("/admin/config/redirects/delete", remove.clone())
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    admin.post("/admin/config/redirects/delete", remove).await;
    assert_eq!(visitor.html("/old").await.status, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_redirect_cannot_take_the_path_of_a_page_of_the_site(db: PgPool) {
    let admin = Client::site(&db).await.log_in("admin").await;
    for source in [
        "/user/login",
        "/admin/types",
        "/sitemap.xml",
        "/robots.txt",
        "/node/5",
    ] {
        let form = json!({ "source": source, "target": "/new", "status": 301 });
        let reply = admin.post("/admin/config/redirects", form).await;
        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY, "{source}");
        assert!(reply.props()["errors"]["source"].is_string(), "{source}");
    }
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn redirects_to_other_sites_must_be_https_and_are_made_on_purpose(db: PgPool) {
    let admin = Client::site(&db).await.log_in("admin").await;
    for target in [
        "http://example.com/a",
        "//example.com/a",
        "javascript:alert(1)",
    ] {
        let form = json!({ "source": "/a", "target": target, "status": 301 });
        let reply = admin.post("/admin/config/redirects", form).await;
        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY, "{target}");
    }
    let form = json!({ "source": "/a", "target": "https://example.com/a", "status": 301 });
    assert_eq!(
        admin.post("/admin/config/redirects", form).await.status,
        StatusCode::SEE_OTHER
    );
    let reply = admin.html("/a").await;
    assert_eq!(reply.location.as_deref(), Some("https://example.com/a"));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_redirect_that_makes_a_loop_or_a_chain_is_refused(db: PgPool) {
    let admin = Client::site(&db).await.log_in("admin").await;
    let add = |source: &str, target: &str| {
        admin.post(
            "/admin/config/redirects",
            json!({ "source": source, "target": target, "status": 301 }),
        )
    };
    assert_eq!(
        add("/a", "/a").await.status,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(add("/a", "/b").await.status, StatusCode::SEE_OTHER);
    assert_eq!(
        add("/b", "/c").await.status,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(
        add("/z", "/a").await.status,
        StatusCode::UNPROCESSABLE_ENTITY
    );
}

fn urls(xml: &str) -> Vec<String> {
    xml.split("<loc>")
        .skip(1)
        .map(|part| part.split("</loc>").next().unwrap().to_owned())
        .collect()
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn the_sitemap_lists_what_visitors_may_see_with_the_address_of_the_site(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    admin
        .post("/node/add/article", article("Live", "/live", None))
        .await;
    let mut draft = article("Draft", "/draft", None);
    draft["state"] = json!("draft");
    admin.post("/node/add/article", draft).await;

    // Asked under another name, the addresses still use the one of the site.
    let reply = visitor.html("/sitemap.xml").await;
    assert_eq!(reply.status, StatusCode::OK);
    assert!(reply.content_type.unwrap().starts_with("application/xml"));
    assert_eq!(urls(&reply.body), [format!("{SITE_URL}/live")]);
    assert!(reply.body.contains("<lastmod>20"));
    // Whoever asks gets the same list, even someone who can see drafts.
    assert_eq!(admin.html("/sitemap.xml").await.body, reply.body);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn the_sitemap_changes_when_content_does(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    assert!(urls(&visitor.html("/sitemap.xml").await.body).is_empty());
    admin
        .post("/node/add/article", article("Live", "/live", None))
        .await;
    assert_eq!(urls(&visitor.html("/sitemap.xml").await.body).len(), 1);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_large_sitemap_is_split_into_files(db: PgPool) {
    let visitor = Client::with(&db, app(&db).with_sitemap_size(2)).await;
    let admin = visitor.log_in("admin").await;
    for index in 0..5 {
        let alias = format!("/page-{index}");
        admin
            .post("/node/add/article", article("Page", &alias, None))
            .await;
    }
    let index = visitor.html("/sitemap.xml").await;
    assert!(index.body.contains("<sitemapindex"));
    assert_eq!(
        urls(&index.body),
        (1..=3)
            .map(|n| format!("{SITE_URL}/sitemap/{n}.xml"))
            .collect::<Vec<_>>()
    );
    let mut all = Vec::new();
    for number in 1..=3 {
        let file = visitor.html(&format!("/sitemap/{number}.xml")).await;
        assert_eq!(file.status, StatusCode::OK);
        all.extend(urls(&file.body));
    }
    assert_eq!(all.len(), 5);
    assert_eq!(
        visitor.html("/sitemap/4.xml").await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        visitor.html("/sitemap/0.xml").await.status,
        StatusCode::NOT_FOUND
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn types_that_are_switched_off_are_not_in_the_sitemap(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    admin
        .post("/node/add/article", article("Live", "/live", None))
        .await;
    assert_eq!(urls(&visitor.html("/sitemap.xml").await.body).len(), 1);
    let url = "/admin/types/article";
    let original = admin.get(url).await.props()["type"].take();
    let mut changed = original.clone();
    changed["seo"] = json!({ "in_sitemap": false });
    admin
        .post(url, json!({ "original": original, "changed": changed }))
        .await;
    assert!(urls(&visitor.html("/sitemap.xml").await.body).is_empty());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn robots_txt_names_the_sitemap_of_the_site(db: PgPool) {
    let visitor = Client::site(&db).await;
    let reply = visitor.html("/robots.txt").await;
    assert_eq!(reply.status, StatusCode::OK);
    assert!(reply.content_type.unwrap().starts_with("text/plain"));
    assert!(
        reply
            .body
            .contains(&format!("Sitemap: {SITE_URL}/sitemap.xml"))
    );
    assert!(reply.body.contains("Disallow: /admin/"));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn pages_have_their_tags_in_the_head_without_scripts(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    admin
        .post(
            "/node/add/article",
            article("Hello \"><script>alert(1)</script>", "/hello", None),
        )
        .await;
    let page = visitor.html("/hello").await.body;
    let head = page.split("</head>").next().unwrap();
    assert!(
        head.contains("<title>Hello &quot;&gt;&lt;script&gt;"),
        "{head}"
    );
    assert!(head.contains(&format!(
        "<link rel=\"canonical\" href=\"{SITE_URL}/hello\">"
    )));
    assert!(head.contains("property=\"og:title\""));
    assert!(head.contains("name=\"twitter:card\""));
    assert!(!head.contains("<script>alert"), "{head}");
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn pages_of_a_type_use_the_description_and_overrides_of_the_editors(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    let url = "/admin/types/article";
    let original = admin.get(url).await.props()["type"].take();
    let mut changed = original.clone();
    changed["seo"] = json!({ "description_field": "body", "in_sitemap": true });
    changed["fields"].as_array_mut().unwrap().push(
        json!({ "name": "search", "label": "Search", "field_type": "meta", "required": false,
                "multiple": false, "vocabulary": null }),
    );
    let saved = admin
        .post(url, json!({ "original": original, "changed": changed }))
        .await;
    assert_eq!(saved.status, StatusCode::SEE_OTHER, "{}", saved.body);

    admin
        .post("/node/add/article", article("Plain", "/plain", None))
        .await;
    let head = visitor.html("/plain").await.body;
    assert!(
        head.contains("name=\"description\" content=\"About this\""),
        "{head}"
    );

    let mut own = article("Own", "/own", None);
    own["fields"]["search"] = json!([{ "type": "meta", "value": {
        "title": "Better \"title\"", "description": "Short & sweet", "noindex": true } }]);
    let reply = admin.post("/node/add/article", own).await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER, "{}", reply.body);
    let head = visitor.html("/own").await.body;
    assert!(
        head.contains("<title>Better &quot;title&quot; | "),
        "{head}"
    );
    assert!(head.contains("content=\"Short &amp; sweet\""));
    assert!(head.contains("name=\"robots\" content=\"noindex\""));
    // Left out of the sitemap too.
    assert_eq!(
        urls(&visitor.html("/sitemap.xml").await.body),
        [format!("{SITE_URL}/plain")]
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn paths_are_made_from_the_pattern_of_the_type_and_regenerated_on_request(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    admin
        .post("/node/add/article", article("Old one", "/hand-made", None))
        .await;

    let url = "/admin/types/article";
    let original = admin.get(url).await.props()["type"].take();
    let mut changed = original.clone();
    changed["path_pattern"] = json!("/news/[title]");
    assert_eq!(
        admin
            .post(url, json!({ "original": original, "changed": changed }))
            .await
            .status,
        StatusCode::SEE_OTHER
    );
    let mut unknown = admin.get(url).await.props()["type"].take();
    unknown["path_pattern"] = json!("/[field:nope]");
    let reply = admin
        .post(url, json!({ "original": changed, "changed": unknown }))
        .await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(reply.props()["errors"]["path_pattern"].is_string());

    // The form offers the pattern, and the server makes the path.
    let form = admin.get("/node/add/article").await.props();
    assert_eq!(form["autoAlias"], true);
    let mut new = article("Ærø café!", "", None);
    new["auto_alias"] = json!(true);
    assert_eq!(
        admin
            .post("/node/add/article", new.clone())
            .await
            .location
            .as_deref(),
        Some("/news/aero-cafe")
    );
    assert_eq!(
        admin
            .post("/node/add/article", new)
            .await
            .location
            .as_deref(),
        Some("/news/aero-cafe-2")
    );
    // Someone who types a path keeps it.
    admin
        .post("/node/add/article", article("Typed", "/typed", None))
        .await;
    assert_eq!(visitor.get("/typed").await.status, StatusCode::OK);

    // Regenerating is a job, for the permission holders only.
    let queue = format!("{url}/paths");
    assert_eq!(
        visitor
            .post(&queue, json!({ "only_missing": false }))
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        admin
            .post(&queue, json!({ "only_missing": false }))
            .await
            .status,
        StatusCode::SEE_OTHER
    );
    let queued =
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM jobs WHERE kind = 'regenerate_paths'")
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(queued, 1);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn the_job_gives_old_content_its_new_path_and_leaves_a_redirect(db: PgPool) {
    let app = app(&db);
    let mut system = rustpal_system::System::new(db.clone());
    for handler in app.modules().job_handlers() {
        system.register_job(handler).unwrap();
    }
    let visitor = Client::with(&db, app).await;
    let admin = visitor.log_in("admin").await;
    admin
        .post("/node/add/article", article("Old one", "/hand-made", None))
        .await;
    let url = "/admin/types/article";
    let original = admin.get(url).await.props()["type"].take();
    let mut changed = original.clone();
    changed["path_pattern"] = json!("/news/[title]");
    admin
        .post(url, json!({ "original": original, "changed": changed }))
        .await;
    admin
        .post(&format!("{url}/paths"), json!({ "only_missing": false }))
        .await;
    for _ in 0..5 {
        system.tick().await.unwrap();
    }
    assert_eq!(visitor.get("/news/old-one").await.status, StatusCode::OK);
    let reply = visitor.html("/hand-made").await;
    assert_eq!(reply.status, StatusCode::MOVED_PERMANENTLY);
    assert_eq!(reply.location.as_deref(), Some("/news/old-one"));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_rendered_page_has_one_title_and_the_tags_of_the_server(db: PgPool) {
    let render = || async {
        axum::Json(json!({
            "head": ["<title>Svelte title</title><meta name=\"x\">"],
            "body": "<p>Rendered</p>"
        }))
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let stub = Router::new().route("/render", axum::routing::post(render));
    tokio::spawn(async move { axum::serve(listener, stub).await });
    let renderer = rustpal_web::Renderer::new(&url).unwrap();
    let visitor = Client::with(&db, app(&db).with_renderer(renderer)).await;
    let admin = visitor.log_in("admin").await;
    admin
        .post("/node/add/article", article("Hello", "/hello", None))
        .await;
    let page = visitor.html("/hello").await.body;
    assert!(page.contains("<p>Rendered</p>"));
    assert_eq!(page.matches("<title>").count(), 1, "{page}");
    assert!(page.contains("<title>Hello | "));
    assert!(page.contains("<meta name=\"x\">"));
    assert!(page.contains("rel=\"canonical\""));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn old_paths_of_content_that_visitors_may_not_see_answer_as_if_unknown(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    admin
        .post("/node/add/article", article("Launch", "/launch", None))
        .await;
    let id = node_id(&admin, "/launch").await;
    let form = admin.get(&format!("/node/{id}/edit")).await.props();
    let revision = form["node"]["revision"].as_i64();
    let mut hidden = article("Launch", "/secret-acquisition", revision);
    hidden["state"] = json!("draft");
    let reply = admin.post(&format!("/node/{id}/edit"), hidden).await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER, "{}", reply.body);

    // The old path says nothing: no redirect, no Location, same as a path
    // that never existed.
    let old = visitor.html("/launch").await;
    let never = visitor.html("/never-existed").await;
    assert_eq!(old.status, StatusCode::NOT_FOUND);
    assert_eq!(old.location, None);
    assert_eq!(old.status, never.status);
    assert!(!old.body.contains("secret-acquisition"));
    // Whoever may see the draft is still sent on.
    let reply = admin.html("/launch").await;
    assert_eq!(reply.status, StatusCode::MOVED_PERMANENTLY);
    assert_eq!(reply.location.as_deref(), Some("/secret-acquisition"));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_sitemap_file_number_that_is_too_large_is_not_found(db: PgPool) {
    let visitor = Client::site(&db).await;
    for number in ["99999999999999999", "9223372036854775807"] {
        let reply = visitor.html(&format!("/sitemap/{number}.xml")).await;
        assert_eq!(reply.status, StatusCode::NOT_FOUND, "{number}");
    }
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_redirect_target_with_a_control_character_is_refused(db: PgPool) {
    let visitor = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    for target in ["/t?x=\u{1}", "/t?x=a b", "/t?x=a\nb"] {
        let form = json!({ "source": "/q", "target": target, "status": 301 });
        let reply = admin.post("/admin/config/redirects", form).await;
        assert_ne!(reply.status, StatusCode::SEE_OTHER, "{target:?}");
        assert_eq!(visitor.html("/q").await.status, StatusCode::NOT_FOUND);
    }
    let form = json!({ "source": "/q", "target": "/t?x=1", "status": 301 });
    admin.post("/admin/config/redirects", form).await;
    let reply = visitor.html("/q").await;
    assert_eq!(reply.location.as_deref(), Some("/t?x=1"));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_batch_that_runs_twice_does_not_start_a_second_chain(db: PgPool) {
    let app = app(&db);
    let mut system = rustpal_system::System::new(db.clone());
    for handler in app.modules().job_handlers() {
        system.register_job(handler).unwrap();
    }
    let visitor = Client::with(&db, app).await;
    let admin = visitor.log_in("admin").await;
    let url = "/admin/types/article";
    let original = admin.get(url).await.props()["type"].take();
    let mut changed = original.clone();
    changed["path_pattern"] = json!("/news/[title]");
    admin
        .post(url, json!({ "original": original, "changed": changed }))
        .await;
    let content = rustpal_entity::Content::new(db.clone()).unwrap();
    for number in 0..=rustpal_entity::REGENERATE_BATCH {
        let mut node = rustpal_entity::Node::new("article", None);
        node.title = format!("News {number}");
        content.save(node, None).await.unwrap();
    }
    admin
        .post(&format!("{url}/paths"), json!({ "only_missing": false }))
        .await;
    // The same batch is queued twice, as when a crash left it behind.
    sqlx::query("DELETE FROM jobs WHERE kind <> 'regenerate_paths'")
        .execute(&db)
        .await
        .unwrap();
    sqlx::query("INSERT INTO jobs (kind, payload) SELECT kind, payload FROM jobs")
        .execute(&db)
        .await
        .unwrap();
    let mut ran = 0;
    for _ in 0..4 {
        ran += system.tick().await.unwrap();
    }
    // The first batch twice, and the second batch once.
    assert_eq!(ran, 3);
}
