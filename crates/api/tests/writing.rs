#![allow(clippy::unwrap_used)]

mod common;

use axum::http::{Method, StatusCode};
use common::Site;
use rustpal_core::FieldValue;
use rustpal_entity::State;
use serde_json::{Value, json};
use sqlx::PgPool;

const EDITOR: [&str; 5] = [
    "access content",
    "create article content",
    "edit any article content",
    "delete any article content",
    "view any unpublished content",
];
const LIST: &str = "/content/article";

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn content_can_be_created_changed_and_deleted(db: PgPool) {
    let site = Site::new(db).await;
    let token = site.token("editor", &EDITOR, false).await;
    let tags = site.content.vocabulary("tags").await.unwrap();
    site.content.add_term(&tags, "Rust").await.unwrap();
    let tag = site.get("/terms/tags").await.1["data"][0]["id"].take();
    let photo = site.add_photo().await;
    let text = format!("<p>Hi</p><img data-media=\"{photo}\" onerror=\"alert(1)\">");
    let fields = json!({ "body": text, "seats": 5, "tags": [tag], "photo": photo });
    let body = json!({ "title": "One", "state": "published", "path": "/one", "fields": fields });
    let created = site.send(Method::POST, LIST, &token, None, &body).await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.body);
    let url = created.location.unwrap();
    let url = url.strip_prefix("/api/v1").unwrap();
    assert_eq!(site.get(url).await.1, created.body);

    // Sending everything back changes nothing, not even the image.
    let etag = created.etag.as_deref();
    let same = site
        .send(Method::PATCH, url, &token, etag, &created.body)
        .await;
    assert_eq!(same.status, StatusCode::OK, "{}", same.body);
    assert_eq!(same.body["fields"], created.body["fields"]);
    site.check("/content/article/{id}", &same.body).await;

    let change = json!({ "title": "Two", "fields": { "seats": null } });
    let changed = site
        .send(Method::PATCH, url, &token, same.etag.as_deref(), &change)
        .await
        .body;
    assert_eq!(
        (&changed["title"], &changed["path"]),
        (&json!("Two"), &json!("/one"))
    );
    assert_eq!(
        (&changed["fields"]["seats"], &changed["fields"]["photo"]),
        (&Value::Null, &json!(photo))
    );

    let deleted = site
        .send(Method::DELETE, url, &token, None, &Value::Null)
        .await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT);
    assert_eq!(site.get(url).await.0, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn newer_work_is_not_overwritten(db: PgPool) {
    let site = Site::new(db).await;
    let token = site.token("editor", &EDITOR, false).await;
    let created = site
        .send(Method::POST, LIST, &token, None, &json!({ "title": "One" }))
        .await;
    let url = format!("{LIST}/{}", created.body["id"].as_str().unwrap());
    let change = json!({ "title": "Two" });
    let patch = async |etag| {
        site.send(Method::PATCH, &url, &token, etag, &change)
            .await
            .status
    };
    let etag = created.etag.as_deref();
    assert_eq!(patch(None).await, StatusCode::PRECONDITION_REQUIRED);
    assert_eq!(patch(etag).await, StatusCode::OK);
    assert_eq!(patch(etag).await, StatusCode::PRECONDITION_FAILED);
    let delete = site
        .send(Method::DELETE, &url, &token, etag, &Value::Null)
        .await;
    assert_eq!(delete.status, StatusCode::PRECONDITION_FAILED);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn every_mistake_is_pointed_out(db: PgPool) {
    let site = Site::new(db).await;
    let token = site.token("editor", &EDITOR, false).await;
    let pointers = async |body: Value| {
        let reply = site.send(Method::POST, LIST, &token, None, &body).await;
        assert_eq!(
            reply.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{}",
            reply.body
        );
        let errors = reply.body["errors"].as_array().unwrap().clone();
        errors
            .into_iter()
            .map(|e| e["pointer"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    let wrong = json!({
        "title": 1,
        "titel": "x",
        "state": "live",
        "fields": { "photo": "x", "tags": "x", "missing": 1 },
    });
    let expected = [
        "/fields/missing",
        "/fields/photo",
        "/fields/tags",
        "/state",
        "/titel",
        "/title",
    ];
    assert_eq!(pointers(wrong).await, expected);
    let wrong = json!({ "path": "no slash", "fields": { "seats": "five" } });
    assert_eq!(pointers(wrong).await, ["/path", "/fields/seats", "/title"]);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn tokens_can_do_no_more_than_their_owner(db: PgPool) {
    let site = Site::new(db).await;
    site.add("One", State::Published, &[("seats", FieldValue::Int(1))])
        .await;
    let one = site.get(LIST).await.1["data"][0].take();
    let url = format!("{LIST}/{}", one["id"].as_str().unwrap());
    let reader = site.token("reader", &["access content"], false).await;
    let limited = site.token("limited", &EDITOR, true).await;
    let body = json!({ "title": "Two" });
    for token in [&reader, &limited] {
        for (method, url) in [
            (Method::POST, LIST),
            (Method::PATCH, &url),
            (Method::DELETE, &url),
        ] {
            let reply = site.send(method, url, token, Some("*"), &body).await;
            assert_eq!(reply.status, StatusCode::FORBIDDEN);
        }
    }
    let nobody = site.send(Method::DELETE, &url, "wrong", None, &body).await;
    assert_eq!(nobody.status, StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn moderation_applies_to_programs_too(db: PgPool) {
    let site = Site::new(db).await;
    site.add("Live", State::Published, &[]).await;
    let original = site.content.content_type("article").await.unwrap();
    let mut moderated = original.clone();
    moderated.moderated = true;
    site.content
        .update_type(&original, &moderated)
        .await
        .unwrap();
    let token = site.token("editor", &EDITOR, false).await;
    let live = site.get(LIST).await.1["data"][0].take();
    let url = format!("{LIST}/{}", live["id"].as_str().unwrap());
    let latest = format!("{url}?version=latest");
    let etag = site
        .send(Method::GET, &latest, &token, None, &Value::Null)
        .await
        .etag;

    let change = json!({ "title": "Changed" });
    let reply = site
        .send(Method::PATCH, &url, &token, etag.as_deref(), &change)
        .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    assert!(reply.body["detail"].as_str().unwrap().contains("draft"));
    let change = json!({ "title": "Changed", "state": "review" });
    let draft = site
        .send(Method::PATCH, &url, &token, etag.as_deref(), &change)
        .await;
    assert_eq!(
        (draft.status, &draft.body["state"]),
        (StatusCode::OK, &json!("review"))
    );
    assert_eq!(site.get(&url).await.1["title"], "Live");
    assert_eq!(site.get(&latest).await.0, StatusCode::UNAUTHORIZED);
    let waiting = site
        .send(Method::GET, &latest, &token, None, &Value::Null)
        .await;
    assert_eq!((&waiting.body, waiting.etag), (&draft.body, draft.etag));
}
