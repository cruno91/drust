#![allow(clippy::unwrap_used)]

mod common;

use axum::http::{Method, StatusCode};
use common::Site;
use rustpal_entity::{ContentType, FieldDefinition, ListOption};
use serde_json::{Value, json};
use sqlx::PgPool;

const EDITOR: [&str; 5] = [
    "access content",
    "create event content",
    "edit any event content",
    "delete any event content",
    "view any unpublished content",
];

fn event() -> ContentType {
    let field = |name: &str, field_type: &str, multiple| FieldDefinition {
        name: name.into(),
        label: name.into(),
        field_type: field_type.into(),
        required: false,
        multiple,
        ..Default::default()
    };
    let mut size = field("size", "list", false);
    size.options = ["small", "large"]
        .map(|key| ListOption {
            key: key.into(),
            label: key.into(),
        })
        .to_vec();
    ContentType {
        preview_url: None,
        id: "event".into(),
        label: "Event".into(),
        workflow: None,
        fields: vec![
            field("day", "date", false),
            field("start", "date_time", false),
            field("website", "link", false),
            size,
            field("contact", "email", false),
            field("price", "decimal", false),
            field("related", "content", true),
        ],
        ..Default::default()
    }
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn every_new_field_type_survives_a_round_trip(db: PgPool) {
    let site = Site::new(db).await;
    site.content.create_type(&event()).await.unwrap();
    let token = site.token("editor", &EDITOR, false).await;
    site.add("Other", rustpal_entity::State::published(), &[])
        .await;
    let other = site.get("/content/article").await.1["data"][0]["id"].take();

    let fields = json!({
        "day": "2026-12-04",
        "start": "2026-12-04T10:30:00Z",
        "website": { "url": "https://example.com/docs", "title": "Docs" },
        "size": "large",
        "contact": "hello@example.com",
        "price": 12.5,
        "related": [other],
    });
    let body = json!({ "title": "Meetup", "state": "published", "fields": fields });
    let created = site
        .send(Method::POST, "/content/event", &token, None, &body)
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.body);
    assert_eq!(created.body["fields"], fields);

    let url = created.location.unwrap();
    let url = url.strip_prefix("/api/v1").unwrap();
    let etag = created.etag.as_deref();
    let same = site
        .send(Method::PATCH, url, &token, etag, &created.body)
        .await;
    assert_eq!(same.status, StatusCode::OK, "{}", same.body);
    assert_eq!(same.body["fields"], created.body["fields"]);
    // Saving it again makes a new version, so `updated_at` may be a second
    // later. It is not compared, because that depends on the clock.
    site.check("/content/event/{id}", &same.body).await;

    let list = site.get("/content/event").await.1;
    assert_eq!(list["data"][0]["fields"], fields);
    site.check("/content/event", &list).await;

    // Everything can be cleared again.
    let clear: Value = ["day", "start", "website", "size", "contact", "price"]
        .iter()
        .map(|name| ((*name).to_owned(), Value::Null))
        .collect();
    let cleared = site
        .send(
            Method::PATCH,
            url,
            &token,
            same.etag.as_deref(),
            &json!({ "fields": clear }),
        )
        .await;
    assert_eq!(cleared.status, StatusCode::OK, "{}", cleared.body);
    assert_eq!(cleared.body["fields"]["website"], Value::Null);
    site.check("/content/event/{id}", &cleared.body).await;
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn bad_values_for_the_new_field_types_are_refused(db: PgPool) {
    let site = Site::new(db).await;
    site.content.create_type(&event()).await.unwrap();
    let token = site.token("editor", &EDITOR, false).await;
    for (name, value) in [
        ("day", json!("2026-02-30")),
        ("day", json!(5)),
        ("start", json!("2026-12-04")),
        (
            "website",
            json!({ "url": "javascript:alert(1)", "title": "x" }),
        ),
        ("website", json!("https://example.com")),
        (
            "website",
            json!({ "url": "https://example.com", "extra": 1 }),
        ),
        ("size", json!("huge")),
        ("contact", json!("nobody")),
        ("price", json!("12")),
        ("related", json!(["not a uuid"])),
    ] {
        let body = json!({ "title": "Bad", "fields": { name: value } });
        let reply = site
            .send(Method::POST, "/content/event", &token, None, &body)
            .await;
        assert_eq!(
            reply.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{name}: {}",
            reply.body
        );
    }
}
