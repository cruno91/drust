#![allow(clippy::unwrap_used)]

mod common;

use axum::http::StatusCode;
use common::Site;
use rustpal_core::{EntityId, FieldValue};
use rustpal_entity::State;
use serde_json::{Value, json};
use sqlx::PgPool;

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn responses_keep_to_the_contract(db: PgPool) {
    let site = Site::new(db).await;
    let tags = site.content.vocabulary("tags").await.unwrap();
    let rust = site.content.add_term(&tags, "Rust").await.unwrap();
    let photo_uuid = site.add_photo().await;
    let photo: i64 = sqlx::query_scalar("SELECT entity_id FROM media_file")
        .fetch_one(&site.db)
        .await
        .unwrap();
    let text = format!("<p>Hi</p><img data-media=\"{photo}\">");
    let fields = [
        ("body", FieldValue::Html(text.into())),
        ("seats", FieldValue::Int(5)),
        ("tags", FieldValue::Ref(rust)),
        ("photo", FieldValue::Ref(EntityId(photo))),
    ];
    site.add("Full", State::published(), &fields).await;
    site.add("Empty", State::published(), &[]).await;

    let (_, list) = site.get("/content/article").await;
    site.check("/content/article", &list).await;
    assert_eq!(
        list["data"][0]["fields"],
        json!({ "body": null, "seats": null, "tags": [], "photo": null })
    );
    let full = &list["data"][1];
    let (_, one) = site
        .get(&format!(
            "/content/article/{}",
            full["id"].as_str().unwrap()
        ))
        .await;
    site.check("/content/article/{id}", &one).await;
    assert_eq!(one, *full);

    let (_, terms) = site.get("/terms/tags").await;
    site.check("/terms/tags", &terms).await;
    assert_eq!(full["fields"]["tags"], json!([terms["data"][0]["id"]]));
    let photo = full["fields"]["photo"].as_str().unwrap();
    assert_eq!(photo, photo_uuid);
    let (_, media) = site.get(&format!("/media/{photo}")).await;
    site.check("/media/{id}", &media).await;
    let styles = media["styles"].as_object().unwrap();
    assert_eq!(
        styles.keys().collect::<Vec<_>>(),
        ["large", "medium", "thumbnail", "wide"]
    );
    assert!(
        styles["thumbnail"]
            .as_str()
            .unwrap()
            .starts_with("/files/styles/thumbnail/")
    );
    let body = full["fields"]["body"].as_str().unwrap();
    assert!(
        body.contains(photo) && body.contains(media["url"].as_str().unwrap()),
        "{body}"
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn lists_are_read_in_parts(db: PgPool) {
    let site = Site::new(db).await;
    for title in ["a", "b", "c"] {
        site.add(title, State::published(), &[]).await;
    }
    let (_, first) = site.get("/content/article?limit=2").await;
    // Content that is added in the meantime does not move the rest.
    site.add("d", State::published(), &[]).await;
    let cursor = first["next_cursor"].as_str().unwrap();
    let (_, rest) = site
        .get(&format!("/content/article?limit=2&cursor={cursor}"))
        .await;
    assert_eq!(
        (&rest["data"][0]["title"], &rest["next_cursor"]),
        (&json!("a"), &Value::Null)
    );
    for limit in ["x", "0", "101", "-1"] {
        let (status, problem) = site.get(&format!("/content/article?limit={limit}")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{limit}");
        assert!(!problem["detail"].as_str().unwrap().contains("deserialize"));
    }
    let (_, problem) = site.get("/content/article?limit=0").await;
    assert_eq!(
        problem["detail"],
        "The limit must be a whole number from 1 to 100."
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn only_what_is_public_can_be_read_without_a_token(db: PgPool) {
    let site = Site::new(db).await;
    site.add("Draft", State::draft(), &[]).await;
    let (_, drafts) = site.get("/content/article?state=draft").await;
    assert_eq!(drafts["data"], json!([]));
    let uuid: String =
        sqlx::query_scalar("SELECT uuid::text FROM entity WHERE entity_type = 'node'")
            .fetch_one(&site.db)
            .await
            .unwrap();
    for url in ["/media", &format!("/content/article/{uuid}")] {
        let (status, problem) = site.get(url).await;
        assert_eq!(
            (status, &problem["status"]),
            (StatusCode::UNAUTHORIZED, &json!(401)),
            "{url}"
        );
    }
    for url in [
        "/content/missing",
        "/content/article/1",
        "/missing",
        &format!("/content/page/{uuid}"),
    ] {
        assert_eq!(site.get(url).await.0, StatusCode::NOT_FOUND, "{url}");
    }

    site.open(false).await;
    for url in ["/content/article", "/terms/tags", "/openapi.json"] {
        assert_eq!(site.get(url).await.0, StatusCode::UNAUTHORIZED, "{url}");
    }
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn too_many_requests_are_refused(db: PgPool) {
    let site = Site::new(db).await;
    for _ in 0..300 {
        assert_eq!(site.get("/missing").await.0, StatusCode::NOT_FOUND);
    }
    assert_eq!(site.get("/missing").await.0, StatusCode::TOO_MANY_REQUESTS);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_transition_out_of_a_state_gives_sight_of_it_through_the_api(db: PgPool) {
    let site = Site::new(db).await;
    let original = site.content.content_type("article").await.unwrap();
    let mut moderated = original.clone();
    moderated.workflow = Some("editorial".into());
    site.content
        .update_type(&original, &moderated)
        .await
        .unwrap();
    site.add("Old", State::published(), &[]).await;
    let node = site.content.recent(false, 1).await.unwrap().remove(0);
    let mut archived = node.clone();
    archived.state = State::new("archived");
    site.content.save(archived, None).await.unwrap();
    site.add("Wip", State::draft(), &[]).await;

    let keeper = site
        .token(
            "keeper",
            &["access content", "use editorial transition restore"],
            true,
        )
        .await;
    let other = site.token("other", &["access content"], true).await;
    let read = |url: &'static str, token: String| {
        let site = &site;
        async move {
            site.send(axum::http::Method::GET, url, &token, None, &json!({}))
                .await
        }
    };
    let found = read("/content/article?state=archived", keeper.clone()).await;
    assert_eq!(
        found.body["data"].as_array().unwrap().len(),
        1,
        "{}",
        found.body
    );
    // Not drafts, which no transition of theirs leaves.
    let drafts = read("/content/article?state=draft", keeper.clone()).await;
    assert_eq!(drafts.body["data"], json!([]));
    // Someone without the transition sees nothing in that state.
    let none = read("/content/article?state=archived", other.clone()).await;
    assert_eq!(none.body["data"], json!([]));
    let id = found.body["data"][0]["id"].as_str().unwrap().to_owned();
    let url = format!("/content/article/{id}");
    let single = site
        .send(axum::http::Method::GET, &url, &keeper, None, &json!({}))
        .await;
    assert_eq!(single.status, StatusCode::OK);
    let refused = site
        .send(axum::http::Method::GET, &url, &other, None, &json!({}))
        .await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
}
