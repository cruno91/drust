#![allow(clippy::unwrap_used)]

mod common;

use axum::http::StatusCode;
use common::Site;
use rustpal_core::{EntityId, FieldValue};
use rustpal_entity::{ContentType, FieldDefinition, ListOption, Node, State};
use serde_json::{Value, json};
use sqlx::PgPool;

fn field(name: &str, field_type: &str, multiple: bool) -> FieldDefinition {
    FieldDefinition {
        name: name.into(),
        label: name.into(),
        field_type: field_type.into(),
        required: false,
        multiple,
        vocabulary: (field_type == "term").then(|| "tags".into()),
        options: if field_type == "list" {
            ["rock", "jazz", "folk"]
                .map(|key| ListOption {
                    key: key.into(),
                    label: key.into(),
                })
                .to_vec()
        } else {
            vec![]
        },
        content_types: vec![],
        image_style: None,
    }
}

async fn site(db: PgPool) -> Site {
    let site = Site::new(db).await;
    let gig = ContentType {
        preview_url: None,
        id: "gig".into(),
        label: "Gig".into(),
        workflow: None,
        fields: vec![
            field("day", "date", false),
            field("city", "text", false),
            field("genres", "list", true),
            field("seats", "integer", false),
            field("rating", "decimal", false),
            field("tags", "term", true),
        ],
        ..Default::default()
    };
    site.content.create_type(&gig).await.unwrap();
    site
}

async fn gig(site: &Site, title: &str, state: State, fields: Vec<(&str, FieldValue)>) -> EntityId {
    let mut node = Node::new("gig", None);
    node.title = title.into();
    node.state = state;
    for (name, value) in fields {
        node.fields.entry(name.into()).or_default().push(value);
    }
    site.content.save(node, None).await.unwrap()
}

fn titles(list: &Value) -> Vec<&str> {
    list["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["title"].as_str().unwrap())
        .collect()
}

/// Three published gigs and a draft.
async fn gigs(site: &Site) {
    let text = |value: &str| FieldValue::Text(value.into());
    let day = |value: &str| FieldValue::Date(value.into());
    gig(
        site,
        "Alpha",
        State::published(),
        vec![
            ("day", day("2026-03-01")),
            ("city", text("Oslo")),
            ("genres", text("rock")),
            ("genres", text("folk")),
            ("seats", FieldValue::Int(100)),
            ("rating", FieldValue::Float(4.5)),
        ],
    )
    .await;
    gig(
        site,
        "Bravo",
        State::published(),
        vec![
            ("day", day("2026-05-10")),
            ("city", text("Bergen")),
            ("genres", text("jazz")),
            ("seats", FieldValue::Int(20)),
            ("rating", FieldValue::Float(3.0)),
        ],
    )
    .await;
    gig(
        site,
        "Charlie",
        State::published(),
        vec![
            ("day", day("2026-07-20")),
            ("city", text("Oslo Harbour")),
            ("genres", text("rock")),
            ("seats", FieldValue::Int(300)),
        ],
    )
    .await;
    gig(
        site,
        "Hidden",
        State::draft(),
        vec![("day", day("2026-04-01")), ("seats", FieldValue::Int(5))],
    )
    .await;
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_date_range_a_list_value_and_numbers_filter_the_list(db: PgPool) {
    let site = site(db).await;
    gigs(&site).await;
    let get = |url: &'static str| site.get(url);

    let (status, list) =
        get("/content/gig?filter[day][gte]=2026-04-01&filter[day][lte]=2026-06-30").await;
    assert_eq!(status, StatusCode::OK);
    site.check("/content/gig", &list).await;
    assert_eq!(titles(&list), ["Bravo"]);

    // Any value of a list field counts, and `eq` is the default.
    let (_, rock) = get("/content/gig?filter[genres]=rock").await;
    assert_eq!(titles(&rock), ["Charlie", "Alpha"]);
    let (_, folk) = get("/content/gig?filter[genres][eq]=folk").await;
    assert_eq!(titles(&folk), ["Alpha"]);

    let (_, seats) = get("/content/gig?filter[seats][gte]=50&filter[seats][lte]=200").await;
    assert_eq!(titles(&seats), ["Alpha"]);
    let (_, rating) = get("/content/gig?filter[rating][gte]=3.5").await;
    assert_eq!(titles(&rating), ["Alpha"]);
    let (_, exact) = get("/content/gig?filter[seats]=20").await;
    assert_eq!(titles(&exact), ["Bravo"]);
    let (_, city) = get("/content/gig?filter[city][contains]=oslo").await;
    assert_eq!(titles(&city), ["Charlie", "Alpha"]);
    let (_, title) = get("/content/gig?filter[title][contains]=brav").await;
    assert_eq!(titles(&title), ["Bravo"]);
    // The draft is never found, whatever it matches.
    let (_, none) = get("/content/gig?filter[seats]=5").await;
    assert_eq!(titles(&none), Vec::<&str>::new());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn terms_are_filtered_by_their_id(db: PgPool) {
    let site = site(db).await;
    let tags = site.content.vocabulary("tags").await.unwrap();
    let rust = site.content.add_term(&tags, "Rust").await.unwrap();
    gig(
        &site,
        "Tagged",
        State::published(),
        vec![("tags", FieldValue::Ref(rust))],
    )
    .await;
    gig(&site, "Plain", State::published(), vec![]).await;
    let uuid = site.uuid(rust).await;
    let (_, list) = site.get(&format!("/content/gig?filter[tags]={uuid}")).await;
    assert_eq!(titles(&list), ["Tagged"]);
    let (status, none) = site
        .get("/content/gig?filter[tags]=00000000-0000-4000-8000-000000000000")
        .await;
    assert_eq!((status, titles(&none)), (StatusCode::OK, vec![]));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_filter_that_cannot_work_is_a_400_that_names_it(db: PgPool) {
    let site = site(db).await;
    for (url, name) in [
        ("/content/gig?filter[x][eq]=1", "filter[x][eq]"),
        ("/content/gig?filter[seats][gte]=many", "filter[seats][gte]"),
        (
            "/content/gig?filter[seats][contains]=1",
            "filter[seats][contains]",
        ),
        ("/content/gig?filter[city][near]=1", "filter[city][near]"),
        ("/content/gig?filter[title]=x", "filter[title]"),
        ("/content/gig?filter[tags][gte]=1", "filter[tags][gte]"),
        ("/content/gig?filter[x", "filter[x"),
        ("/content/gig?sort=nope", "sort"),
        ("/content/gig?sort=tags", "sort"),
        ("/content/gig?sort=relevance", "sort"),
        ("/content/gig?sort=a,b,c,d,e,f", "sort"),
        ("/content/gig?page[offset]=-1", "page[offset]"),
        ("/content/gig?page[offset]=10001", "page[offset]"),
        ("/content/gig?page[offset]=x", "page[offset]"),
        ("/content/gig?state=draft&sort=title", "sort"),
        ("/content/gig?cursor=5&sort=title", "cursor"),
    ] {
        let (status, problem) = site.get(url).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{url}");
        assert!(
            problem["detail"]
                .as_str()
                .unwrap()
                .contains(&format!("`{name}`")),
            "{url}: {problem}"
        );
    }
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn lists_are_sorted_by_several_keys(db: PgPool) {
    let site = site(db).await;
    gigs(&site).await;
    for (url, expected) in [
        ("/content/gig?sort=title", vec!["Alpha", "Bravo", "Charlie"]),
        (
            "/content/gig?sort=-title",
            vec!["Charlie", "Bravo", "Alpha"],
        ),
        ("/content/gig?sort=seats", vec!["Bravo", "Alpha", "Charlie"]),
        ("/content/gig?sort=-day", vec!["Charlie", "Bravo", "Alpha"]),
        (
            "/content/gig?sort=created",
            vec!["Alpha", "Bravo", "Charlie"],
        ),
        // Alpha and Charlie both have the genre rock; the second key decides.
        (
            "/content/gig?filter[genres]=rock&sort=genres,-title",
            vec!["Charlie", "Alpha"],
        ),
        // Without a rating, a gig comes last.
        (
            "/content/gig?sort=-rating",
            vec!["Alpha", "Bravo", "Charlie"],
        ),
    ] {
        let (status, list) = site.get(url).await;
        assert_eq!(status, StatusCode::OK, "{url}");
        assert_eq!(titles(&list), expected, "{url}");
    }
    let (_, list) = site.get("/content/gig?sort=title").await;
    site.check("/content/gig", &list).await;
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_sorted_list_is_read_in_parts_with_an_offset(db: PgPool) {
    let site = site(db).await;
    gigs(&site).await;
    let (_, first) = site.get("/content/gig?sort=title&limit=2").await;
    assert_eq!(titles(&first), ["Alpha", "Bravo"]);
    assert_eq!(first["next_offset"], 2);
    assert_eq!(first["next_cursor"], Value::Null);
    let (_, rest) = site
        .get("/content/gig?sort=title&limit=2&page[offset]=2")
        .await;
    assert_eq!(titles(&rest), ["Charlie"]);
    assert_eq!(rest["next_offset"], Value::Null);
    site.check("/content/gig", &rest).await;
    // An offset alone keeps the newest-first order.
    let (_, offset) = site.get("/content/gig?page[offset]=1").await;
    assert_eq!(titles(&offset), ["Bravo", "Alpha"]);

    // A filter alone is still read by the cursor.
    let (_, filtered) = site.get("/content/gig?filter[genres]=rock&limit=1").await;
    assert_eq!(titles(&filtered), ["Charlie"]);
    let cursor = filtered["next_cursor"].as_str().unwrap();
    assert!(filtered.get("next_offset").is_none());
    let (_, rest) = site
        .get(&format!(
            "/content/gig?filter[genres]=rock&limit=1&cursor={cursor}"
        ))
        .await;
    assert_eq!(titles(&rest), ["Alpha"]);
    assert_eq!(rest["next_cursor"], Value::Null);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn words_find_published_content_and_combine_with_filters(db: PgPool) {
    let site = site(db).await;
    gig(
        &site,
        "Harbour night",
        State::published(),
        vec![("seats", FieldValue::Int(10))],
    )
    .await;
    gig(
        &site,
        "Mountain day",
        State::published(),
        vec![("seats", FieldValue::Int(99))],
    )
    .await;
    gig(&site, "Harbour secret", State::draft(), vec![]).await;
    let (status, found) = site.get("/content/gig?q=harbour").await;
    assert_eq!(status, StatusCode::OK);
    site.check("/content/gig", &found).await;
    assert_eq!(titles(&found), ["Harbour night"]);
    let (_, both) = site
        .get("/content/gig?q=harbour&filter[seats][gte]=50")
        .await;
    assert_eq!(titles(&both), Vec::<&str>::new());
    let (_, explicit) = site.get("/content/gig?q=day&sort=relevance").await;
    assert_eq!(titles(&explicit), ["Mountain day"]);
    // An empty q is no search.
    let (_, all) = site.get("/content/gig?q=").await;
    assert_eq!(titles(&all).len(), 2);

    // What the caller may not see is not found, even by an editor's token that
    // only reads published content: the draft is not in the index at all.
    let editor = site
        .token(
            "editor",
            &["access content", "view any unpublished content"],
            true,
        )
        .await;
    let reply = site
        .fetch("/content/gig?q=secret", Some(&editor), &[])
        .await;
    assert_eq!(reply.body["data"], json!([]));

    // Without the permission to see content, nothing is searched.
    site.open(false).await;
    assert_eq!(
        site.get("/content/gig?q=harbour").await.0,
        StatusCode::UNAUTHORIZED
    );
}
