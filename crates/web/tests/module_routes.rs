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
    http::{HeaderMap, Method, Request, StatusCode, header},
};
use object_store::memory::InMemory;
use rustpal_auth::{Permission, PermissionId, RoleId, User};
use rustpal_core::CacheMetadata;
use rustpal_entity::ACCESS_CONTENT;
use rustpal_extend::{Access, Module, Reply, Route, SiteDefinition};
use rustpal_web::{App, Assets, modules_with, setup};
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

const PASSWORD: &str = "correct horse";
const VIEW_NOTES: PermissionId = PermissionId::new("view notes");

/// A module that adds pages, and counts how often their code runs.
struct Notes {
    runs: Arc<AtomicUsize>,
    paths: Vec<&'static str>,
}

impl Module for Notes {
    fn id(&self) -> &str {
        "notes"
    }
    fn label(&self) -> &str {
        "Notes"
    }
    fn permissions(&self, _: &SiteDefinition) -> Vec<Permission> {
        vec![Permission {
            id: VIEW_NOTES,
            title: "View notes".into(),
            provider: "notes".into(),
            restricted: false,
        }]
    }
    fn routes(&self) -> Vec<Route> {
        let counted = |runs: &Arc<AtomicUsize>| {
            let runs = runs.clone();
            move || runs.fetch_add(1, Ordering::SeqCst)
        };
        let (a, b, c, d) = (
            counted(&self.runs),
            counted(&self.runs),
            counted(&self.runs),
            counted(&self.runs),
        );
        let mut routes = vec![
            Route::get(
                "/notes/{id}",
                Access::Permission(VIEW_NOTES),
                move |request: rustpal_extend::Request| {
                    a();
                    async move {
                        Ok(Reply::page(
                            "Notes",
                            json!({ "id": request.params["id"], "q": request.query.get("q") }),
                        ))
                    }
                },
            ),
            Route::post(
                "/notes",
                Access::Permission(VIEW_NOTES),
                move |_: rustpal_extend::Request| {
                    b();
                    async { Ok(Reply::redirect("/notes/7")) }
                },
            ),
            Route::post(
                "/notes/go",
                Access::Permission(VIEW_NOTES),
                move |request: rustpal_extend::Request| {
                    c();
                    async move { Ok(Reply::redirect(request.body["to"].as_str().unwrap())) }
                },
            ),
            Route::get(
                "/notes-public",
                Access::Permission(ACCESS_CONTENT),
                move |_: rustpal_extend::Request| {
                    let run = d();
                    async move {
                        Ok(Reply::cached(
                            "Notes",
                            json!({ "run": run }),
                            CacheMetadata::default().with_tag("notes"),
                        ))
                    }
                },
            ),
        ];
        routes.extend(self.paths.iter().map(|path| {
            Route::get(
                path,
                Access::Permission(VIEW_NOTES),
                |_: rustpal_extend::Request| async { Ok(Reply::page("Notes", json!({}))) },
            )
        }));
        routes
    }
}

struct Client {
    router: Router,
    cookie: Option<String>,
}

struct Answer {
    status: StatusCode,
    headers: HeaderMap,
    body: String,
}

impl Answer {
    fn props(&self) -> Value {
        serde_json::from_str::<Value>(&self.body).unwrap()["props"].take()
    }
}

fn app(db: &PgPool, notes: Notes) -> rustpal_web::Result<App> {
    let files = Arc::new(InMemory::new());
    let modules = modules_with(db, files.clone(), vec![Arc::new(notes)])?;
    App::with_modules(db.clone(), files, Assets::default(), true, modules)
}

fn notes(paths: &[&'static str]) -> (Notes, Arc<AtomicUsize>) {
    let runs = Arc::new(AtomicUsize::new(0));
    let notes = Notes {
        runs: runs.clone(),
        paths: paths.to_vec(),
    };
    (notes, runs)
}

fn router(app: App) -> rustpal_web::Result<Router> {
    let peer = SocketAddr::from(([192, 0, 2, 1], 1000));
    Ok(app.router(Path::new("none"))?.layer(MockConnectInfo(peer)))
}

impl Client {
    async fn site(db: &PgPool) -> (Self, Arc<AtomicUsize>) {
        setup(db, "admin", PASSWORD).await.unwrap();
        let (module, runs) = notes(&[]);
        let router = router(app(db, module).unwrap()).unwrap();
        let client = Self {
            router,
            cookie: None,
        };
        (client, runs)
    }

    async fn log_in(&self, name: &str) -> Self {
        let body = json!({ "name": name, "password": PASSWORD });
        let reply = self.post("/user/login", body, &[]).await;
        assert_eq!(reply.status, StatusCode::SEE_OTHER);
        let cookie = reply.headers[header::SET_COOKIE].to_str().unwrap();
        Self {
            router: self.router.clone(),
            cookie: Some(cookie.split(';').next().unwrap().to_owned()),
        }
    }

    async fn send(&self, mut request: Request<Body>) -> Answer {
        if let Some(cookie) = &self.cookie {
            request
                .headers_mut()
                .insert(header::COOKIE, cookie.parse().unwrap());
        }
        let response = self.router.clone().oneshot(request).await.unwrap();
        let (parts, body) = response.into_parts();
        let bytes = to_bytes(body, usize::MAX).await.unwrap();
        Answer {
            status: parts.status,
            headers: parts.headers,
            body: String::from_utf8_lossy(&bytes).into_owned(),
        }
    }

    async fn get(&self, url: &str) -> Answer {
        let request = Request::get(url)
            .header("x-inertia", "true")
            .header("x-inertia-version", "");
        self.send(request.body(Body::empty()).unwrap()).await
    }

    async fn post(&self, url: &str, body: Value, headers: &[(&str, &str)]) -> Answer {
        let mut request = Request::builder()
            .method(Method::POST)
            .uri(url)
            .header("host", "site.example")
            .header("x-inertia", "true")
            .header("x-inertia-version", "")
            .header(header::CONTENT_TYPE, "application/json");
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        self.send(request.body(Body::from(body.to_string())).unwrap())
            .await
    }
}

/// Someone with a role that has no permissions.
async fn worker(db: &PgPool, visitor: &Client, admin: &Client) -> Client {
    admin
        .post(
            "/admin/roles",
            json!({ "id": "staff", "label": "Staff" }),
            &[],
        )
        .await;
    let staff = RoleId::new("staff").unwrap();
    User::create(db, "worker", PASSWORD, &[staff])
        .await
        .unwrap();
    visitor.log_in("worker").await
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_page_of_a_module_is_served_like_the_pages_of_the_site(db: PgPool) {
    let (visitor, _) = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;

    let page = admin.get("/notes/5?q=x").await;
    assert_eq!(page.status, StatusCode::OK);
    let props = page.props();
    assert_eq!(props["id"], "5");
    assert_eq!(props["q"], "x");
    // What every page has: the site, the theme and the administration bar.
    assert_eq!(props["site"]["name"], "Rustpal");
    assert_eq!(props["theme"], "default");
    assert_eq!(props["user"]["name"], "admin");
    assert!(props["blocks"].is_array());

    // The server layers add the security header and the first, complete HTML.
    let html = admin
        .send(Request::get("/notes/5").body(Body::empty()).unwrap())
        .await;
    assert!(
        html.headers[header::CONTENT_SECURITY_POLICY]
            .to_str()
            .unwrap()
            .contains("frame-ancestors 'none'")
    );
    assert!(
        html.body
            .contains(r#"<html lang="en" data-theme="default">"#)
    );
    // A page of the site that is not for everyone gives the same answer.
    assert_eq!(visitor.get("/notes/5").await.status, StatusCode::FORBIDDEN);
    // An outdated frontend is reloaded, as everywhere.
    let outdated = Request::get("/notes/5")
        .header("x-inertia", "true")
        .header("x-inertia-version", "old");
    let outdated = admin.send(outdated.body(Body::empty()).unwrap()).await;
    assert_eq!(outdated.status, StatusCode::CONFLICT);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_page_of_a_module_needs_its_permission_before_its_code_runs(db: PgPool) {
    let (visitor, runs) = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    let worker = worker(&db, &visitor, &admin).await;

    for who in [&visitor, &worker] {
        assert_eq!(who.get("/notes/1").await.status, StatusCode::FORBIDDEN);
        let reply = who.post("/notes", json!({}), &[]).await;
        assert_eq!(reply.status, StatusCode::FORBIDDEN);
    }
    assert_eq!(runs.load(Ordering::SeqCst), 0);

    let grant = json!({ "role": "staff", "permission": "view notes", "granted": true });
    admin.post("/admin/permissions", grant, &[]).await;
    assert_eq!(worker.get("/notes/1").await.status, StatusCode::OK);
    assert_eq!(runs.load(Ordering::SeqCst), 1);
    assert_eq!(visitor.get("/notes/1").await.status, StatusCode::FORBIDDEN);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_change_by_a_module_redirects_and_is_refused_from_other_websites(db: PgPool) {
    let (visitor, runs) = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;

    let reply = admin.post("/notes", json!({}), &[]).await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER);
    assert_eq!(reply.headers[header::LOCATION], "/notes/7");
    assert_eq!(runs.load(Ordering::SeqCst), 1);

    for (name, value) in [
        ("sec-fetch-site", "cross-site"),
        ("origin", "https://evil.example"),
    ] {
        let reply = admin.post("/notes", json!({}), &[(name, value)]).await;
        assert_eq!(reply.status, StatusCode::FORBIDDEN, "{name}");
    }
    assert_eq!(runs.load(Ordering::SeqCst), 1, "the code ran");
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_module_can_only_redirect_to_a_path_of_the_site(db: PgPool) {
    let (visitor, _) = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    for to in [
        "//evil.example",
        "https://evil.example",
        "/\\evil.example",
        "evil.example",
        "javascript:alert(1)",
        "",
    ] {
        let reply = admin.post("/notes/go", json!({ "to": to }), &[]).await;
        assert!(!reply.headers.contains_key(header::LOCATION), "{to}");
        assert_eq!(reply.status, StatusCode::INTERNAL_SERVER_ERROR, "{to}");
    }
    let reply = admin
        .post("/notes/go", json!({ "to": "/admin/site?a=b" }), &[])
        .await;
    assert_eq!(reply.headers[header::LOCATION], "/admin/site?a=b");
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_cached_page_of_a_module_is_reused_until_its_tag_changes(db: PgPool) {
    let (visitor, runs) = Client::site(&db).await;
    let first = visitor.get("/notes-public").await;
    assert_eq!(first.status, StatusCode::OK);
    assert_eq!(visitor.get("/notes-public").await.props(), first.props());
    assert_eq!(runs.load(Ordering::SeqCst), 1);

    let mut connection = db.acquire().await.unwrap();
    rustpal_cache::invalidate(&mut connection, &["notes".to_owned()])
        .await
        .unwrap();
    let after = visitor.get("/notes-public").await;
    assert_ne!(after.props()["run"], first.props()["run"]);
    assert_eq!(runs.load(Ordering::SeqCst), 2);

    // Pages that are not cached run every time.
    let admin = visitor.log_in("admin").await;
    admin.get("/notes/1").await;
    admin.get("/notes/1").await;
    assert_eq!(runs.load(Ordering::SeqCst), 4);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_path_that_is_already_used_stops_the_site_from_starting(db: PgPool) {
    // The same path in two modules, or paths that catch each other.
    for paths in [
        &["/notes/{slug}"][..],
        &["/w/{id}", "/w/{*rest}"],
        &["/w/{id}", "/w/{name}"],
    ] {
        let (first, _) = notes(paths);
        assert!(app(&db, first).is_err(), "{paths:?}");
    }

    // A path of the site itself, also when it catches more than the site's.
    for path in [
        "/admin/site",
        "/user/verify/{code}",
        "/",
        "/node/{id}",
        "/node/{*rest}",
    ] {
        let (module, _) = notes(&[path]);
        let app = app(&db, module).unwrap();
        let error = router(app).err().unwrap();
        assert!(
            matches!(error, rustpal_web::Error::RouteTaken(_)),
            "{path}: {error}"
        );
    }
    // Paths that the server cannot take give an error and not a panic.
    for path in [
        "/w/:id",
        "/w/{id",
        "/w/*rest",
        "/w/{*rest}/x",
        "/w/{}",
        "/w/{a}{b}",
    ] {
        let (module, _) = notes(&[path]);
        let started = app(&db, module).and_then(router);
        assert!(started.is_err(), "{path}");
    }
    // And the paths of the server.
    for path in ["/api/x", "/assets/x", "/files/x", "/files"] {
        let (module, _) = notes(&[path]);
        assert!(app(&db, module).is_err(), "{path}");
    }
    // Paths that are free work.
    let (module, _) = notes(&["/notes/{id}/edit", "/node/add/notes", "/w/{*rest}"]);
    assert!(router(app(&db, module).unwrap()).is_ok());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_cached_page_of_a_module_follows_changes_of_who_may_see_it(db: PgPool) {
    let (visitor, runs) = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    assert_eq!(visitor.get("/notes-public").await.status, StatusCode::OK);
    assert_eq!(runs.load(Ordering::SeqCst), 1);

    let change = |granted| json!({ "role": "anonymous", "permission": "access content", "granted": granted });
    admin.post("/admin/permissions", change(false), &[]).await;
    assert_eq!(
        visitor.get("/notes-public").await.status,
        StatusCode::FORBIDDEN
    );
    admin.post("/admin/permissions", change(true), &[]).await;
    assert_eq!(visitor.get("/notes-public").await.status, StatusCode::OK);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn content_and_views_cannot_use_the_path_of_a_page_of_a_module(db: PgPool) {
    let (visitor, _) = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    let article = |alias: &str| json!({ "title": "T", "state": "published", "alias": alias, "fields": {}, "revision": null });
    for alias in ["/notes-public", "/notes/anything"] {
        let reply = admin.post("/node/add/article", article(alias), &[]).await;
        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY, "{alias}");
        assert_eq!(
            reply.props()["errors"]["alias"],
            "This path is used by the site itself."
        );
    }
    let free = admin
        .post("/node/add/article", article("/notes2"), &[])
        .await;
    assert_eq!(free.status, StatusCode::SEE_OTHER);

    let view = |path: &str| {
        json!({ "original": null, "changed": {
            "id": "news", "label": "News", "path": path, "permission": null,
            "content_type": "article", "filters": [],
            "sort": { "by": "created", "descending": true }, "page_size": 2 } })
    };
    let reply = admin.post("/admin/views", view("/notes-public"), &[]).await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        reply.props()["errors"]["path"],
        "This path is used by the site itself."
    );
    let saved = admin.post("/admin/views", view("/news"), &[]).await;
    assert_eq!(saved.status, StatusCode::SEE_OTHER);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_module_that_hides_existing_content_is_reported_at_startup(db: PgPool) {
    setup(&db, "admin", PASSWORD).await.unwrap();
    for alias in ["/notes-public", "/notes/old", "/fine"] {
        sqlx::query("INSERT INTO path_alias (alias, view) VALUES ($1, $1)")
            .bind(alias)
            .execute(&db)
            .await
            .unwrap();
    }
    let (module, _) = notes(&[]);
    let hidden = app(&db, module)
        .unwrap()
        .warn_about_hidden_paths()
        .await
        .unwrap();
    assert_eq!(hidden.len(), 2);
    assert!(hidden.contains(&"/notes/old".to_owned()));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_change_by_a_module_must_be_sent_as_json(db: PgPool) {
    let (visitor, runs) = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    for kind in ["text/plain", "application/x-www-form-urlencoded"] {
        let request = Request::post("/notes")
            .header("host", "site.example")
            .header(header::CONTENT_TYPE, kind)
            .body(Body::from("a=b"))
            .unwrap();
        let reply = admin.send(request).await;
        assert_eq!(reply.status, StatusCode::UNSUPPORTED_MEDIA_TYPE, "{kind}");
    }
    assert_eq!(runs.load(Ordering::SeqCst), 0);
    // No body needs no type, and the type may have parameters.
    let empty = Request::post("/notes").header("host", "site.example");
    let empty = admin.send(empty.body(Body::empty()).unwrap()).await;
    assert_eq!(empty.status, StatusCode::SEE_OTHER);
    let json = Request::post("/notes")
        .header("host", "site.example")
        .header(header::CONTENT_TYPE, "application/json; charset=utf-8")
        .body(Body::from("{}"))
        .unwrap();
    assert_eq!(admin.send(json).await.status, StatusCode::SEE_OTHER);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_redirect_to_a_path_with_other_characters_is_written_out(db: PgPool) {
    let (visitor, _) = Client::site(&db).await;
    let admin = visitor.log_in("admin").await;
    let reply = admin
        .post("/notes/go", json!({ "to": "/café?q=ü" }), &[])
        .await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER);
    assert_eq!(reply.headers[header::LOCATION], "/caf%C3%A9?q=%C3%BC");
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn the_log_page_is_served_by_the_system_module(db: PgPool) {
    let (visitor, _) = Client::site(&db).await;
    assert_eq!(
        visitor.get("/admin/reports/logs").await.status,
        StatusCode::FORBIDDEN
    );
    let admin = visitor.log_in("admin").await;
    let page = admin.get("/admin/reports/logs?level=error&page=0").await;
    assert_eq!(page.status, StatusCode::OK);
    let props = page.props();
    assert_eq!(props["level"], "error");
    assert_eq!(props["page"], 1);
}
