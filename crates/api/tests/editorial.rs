#![allow(clippy::unwrap_used)]

mod common;

use axum::http::{Method, StatusCode, header};
use common::Site;
use rustpal_auth::{ApiToken, Roles};
use rustpal_core::EntityId;
use rustpal_entity::{Node, PreviewKind, State};
use serde_json::{Value, json};
use sqlx::PgPool;

const EDITOR: [&str; 4] = [
    "access content",
    "create article content",
    "edit any article content",
    "view any unpublished content",
];

/// A draft that an editor owns, and the editor's token.
async fn draft(site: &Site) -> (EntityId, String, String) {
    let token = site.token("editor", &EDITOR, false).await;
    let mut node = Node::new("article", None);
    node.title = "Secret".into();
    node.state = State::draft();
    let id = site.content.save(node, None).await.unwrap();
    let uuid = site.uuid(id).await;
    (id, token, uuid)
}

/// A preview link for the node, made by whoever holds the token.
async fn link(site: &Site, id: EntityId, token: &str, kind: PreviewKind) -> String {
    let (user, _) = ApiToken::authenticate(&site.db, token)
        .await
        .unwrap()
        .unwrap();
    let mut connection = site.db.acquire().await.unwrap();
    let permissions = Roles::load(&mut connection)
        .await
        .unwrap()
        .permissions_for(&user.account);
    let node = site.content.load(id).await.unwrap().unwrap();
    site.content
        .create_preview_link(&node, 24, kind, &user.account, &permissions)
        .await
        .unwrap()
}

fn soon() -> String {
    let at = time::OffsetDateTime::now_utc() + time::Duration::days(2);
    at.format(&time::format_description::well_known::Rfc3339)
        .unwrap()
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_preview_link_shows_the_draft_without_a_token_and_is_never_kept(db: PgPool) {
    let site = Site::new(db).await;
    let (id, token, uuid) = draft(&site).await;
    // The draft is not public.
    let hidden = site
        .fetch(&format!("/content/article/{uuid}"), None, &[])
        .await;
    assert_eq!(hidden.status, StatusCode::UNAUTHORIZED);
    let secret = link(&site, id, &token, PreviewKind::Headless).await;
    let shown = site.fetch(&format!("/preview/{secret}"), None, &[]).await;
    assert_eq!(shown.status, StatusCode::OK, "{}", shown.body);
    assert_eq!(shown.body["title"], "Secret");
    assert_eq!(shown.body["state"], "draft");
    assert!(shown.body.get("schedules").is_none());
    site.check("/preview/{token}", &shown.body).await;
    let header = |name: &str| {
        shown
            .headers
            .get(name)
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned()
    };
    assert_eq!(header("cache-control"), "private, no-store");
    assert!(header("x-robots-tag").contains("noindex"));
    assert_eq!(header("referrer-policy"), "no-referrer");
    assert!(shown.headers.get(header::ETAG).is_none());
    assert!(shown.headers.get("cache-tag").is_none());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn unknown_expired_and_stopped_preview_links_all_look_the_same(db: PgPool) {
    let site = Site::new(db.clone()).await;
    let (id, token, _) = draft(&site).await;
    let expired = link(&site, id, &token, PreviewKind::Share).await;
    sqlx::query("UPDATE preview_link SET expires_at = now() - interval '1 minute'")
        .execute(&db)
        .await
        .unwrap();
    let stopped = link(&site, id, &token, PreviewKind::Share).await;
    sqlx::query("UPDATE preview_link SET revoked_at = now() WHERE revoked_at IS NULL AND expires_at > now()")
        .execute(&db)
        .await
        .unwrap();
    let mut seen = vec![];
    for secret in [expired.as_str(), stopped.as_str(), "nothing"] {
        let reply = site.fetch(&format!("/preview/{secret}"), None, &[]).await;
        assert_eq!(reply.status, StatusCode::NOT_FOUND);
        seen.push(reply.body);
    }
    assert!(seen.windows(2).all(|pair| pair[0] == pair[1]));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_preview_link_stops_when_its_maker_is_blocked(db: PgPool) {
    let site = Site::new(db.clone()).await;
    let (id, token, _) = draft(&site).await;
    let secret = link(&site, id, &token, PreviewKind::Share).await;
    let url = format!("/preview/{secret}");
    assert_eq!(site.fetch(&url, None, &[]).await.status, StatusCode::OK);
    sqlx::query("UPDATE users SET active = false WHERE name = 'editor'")
        .execute(&db)
        .await
        .unwrap();
    assert_eq!(
        site.fetch(&url, None, &[]).await.status,
        StatusCode::NOT_FOUND
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_change_can_be_planned_listed_cancelled_and_is_made_on_time(db: PgPool) {
    let site = Site::new(db.clone()).await;
    let (id, token, uuid) = draft(&site).await;
    let item = format!("/content/article/{uuid}");
    let read = site.fetch(&item, Some(&token), &[]).await;
    let etag = read.etag.clone().unwrap();
    assert_eq!(read.body["schedules"], json!([]));
    let url = format!("{item}/schedule");
    let plan = json!({ "transition": "published", "run_at": soon() });
    let made = site
        .send(Method::POST, &url, &token, Some(&etag), &plan)
        .await;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.body);
    assert_eq!(made.body["state"], "waiting");
    assert_eq!(made.body["version"], etag.as_str());
    assert!(made.location.unwrap().contains("/schedule/"));
    // Those who may change the content see the plan; others do not.
    let again = site.fetch(&item, Some(&token), &[]).await;
    assert_eq!(again.body["schedules"][0]["id"], made.body["id"]);
    site.check("/content/article/{id}", &again.body).await;

    // Cancelling it, once; then it is gone.
    let cancel = format!("{url}/{}", made.body["id"]);
    let gone = site
        .send(Method::DELETE, &cancel, &token, None, &json!({}))
        .await;
    assert_eq!(gone.status, StatusCode::NO_CONTENT);
    let twice = site
        .send(Method::DELETE, &cancel, &token, None, &json!({}))
        .await;
    assert_eq!(twice.status, StatusCode::NOT_FOUND);

    // A plan that runs: the task publishes it.
    site.send(Method::POST, &url, &token, Some(&etag), &plan)
        .await;
    sqlx::query("UPDATE scheduled_transition SET run_at = now() - interval '1 minute'")
        .execute(&db)
        .await
        .unwrap();
    let runs = site.content.run_due_schedules(50).await.unwrap();
    assert_eq!(runs[0].result, Ok(()));
    let live = site.fetch(&item, None, &[]).await;
    assert_eq!(live.status, StatusCode::OK);
    assert_eq!(live.body["state"], "published");
    assert!(live.body.get("schedules").is_none());
    let _ = id;
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn planning_a_change_checks_the_request_and_the_callers_rights(db: PgPool) {
    let site = Site::new(db).await;
    let (_, token, uuid) = draft(&site).await;
    let item = format!("/content/article/{uuid}");
    let url = format!("{item}/schedule");
    let etag = site.fetch(&item, Some(&token), &[]).await.etag.unwrap();
    let send = |token: &str, etag: Option<&str>, body: Value| {
        let (site, url) = (&site, url.clone());
        let token = token.to_owned();
        let etag = etag.map(str::to_owned);
        async move {
            site.send(Method::POST, &url, &token, etag.as_deref(), &body)
                .await
        }
    };
    // The version is needed, like when changing content.
    let plan = json!({ "transition": "published", "run_at": soon() });
    let reply = send(&token, None, plan.clone()).await;
    assert_eq!(reply.status, StatusCode::PRECONDITION_REQUIRED);
    // The time needs an offset: a time without one is refused.
    let naive = json!({ "transition": "published", "run_at": "2030-03-01T09:00:00" });
    let reply = send(&token, Some(&etag), naive).await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(reply.body["errors"][0]["pointer"], "/run_at");
    let past = json!({ "transition": "published", "run_at": "2001-03-01T09:00:00Z" });
    let reply = send(&token, Some(&etag), past).await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(reply.body["errors"][0]["pointer"], "/run_at");
    let unknown = json!({ "transition": "nonsense", "run_at": soon() });
    let reply = send(&token, Some(&etag), unknown).await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    // A version of other content is not found.
    let reply = send(&token, Some("\"999999\""), plan.clone()).await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    // Anonymous: 401. Read only: 403. Without the right to edit: 403.
    let reply = send("", Some(&etag), plan.clone()).await;
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
    let reader = site.token("reader", &EDITOR, true).await;
    let reply = send(&reader, Some(&etag), plan.clone()).await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    let viewer = site
        .token(
            "viewer",
            &["access content", "view any unpublished content"],
            false,
        )
        .await;
    let reply = send(&viewer, Some(&etag), plan.clone()).await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    // Nothing was planned by all of that.
    let read = site.fetch(&item, Some(&token), &[]).await;
    assert_eq!(read.body["schedules"], json!([]));
    // Viewers do not see plans.
    let seen = site.fetch(&item, Some(&viewer), &[]).await;
    assert!(seen.body.get("schedules").is_none());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn the_document_describes_previews_and_planned_changes(db: PgPool) {
    let site = Site::new(db).await;
    let (_, document) = site.get("/openapi.json").await;
    assert!(document["paths"]["/preview/{token}"]["get"].is_object());
    let plan = &document["paths"]["/content/article/{id}/schedule"]["post"];
    assert!(plan["parameters"].to_string().contains("If-Match"));
    assert!(plan["responses"]["201"].is_object());
    assert!(document["paths"]["/content/article/{id}/schedule/{schedule}"]["delete"].is_object());
    assert!(document["components"]["schemas"]["Schedule"].is_object());
}
