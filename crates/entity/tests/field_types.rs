#![allow(clippy::unwrap_used)]

use rustpal_core::{EntityId, FieldValue, LinkValue};
use rustpal_entity::{Content, ContentType, Error, FieldDefinition, ListOption, Node};
use sqlx::PgPool;

fn field(name: &str, field_type: &str) -> FieldDefinition {
    FieldDefinition {
        name: name.into(),
        label: name.into(),
        field_type: field_type.into(),
        required: false,
        multiple: false,
        vocabulary: None,
        options: vec![],
        content_types: vec![],
    }
}

fn options(keys: &[&str]) -> Vec<ListOption> {
    keys.iter()
        .map(|key| ListOption {
            key: (*key).into(),
            label: key.to_uppercase(),
        })
        .collect()
}

/// A type with one field of every new kind.
fn event() -> ContentType {
    let mut size = field("size", "list");
    size.options = options(&["small", "large"]);
    let mut related = field("related", "content");
    related.content_types = vec!["event".into()];
    ContentType {
        id: "event".into(),
        label: "Event".into(),
        moderated: false,
        fields: vec![
            field("day", "date"),
            field("start", "date_time"),
            field("website", "link"),
            size,
            field("contact", "email"),
            field("price", "decimal"),
            related,
            field("any", "content"),
        ],
    }
}

fn page() -> ContentType {
    ContentType {
        id: "page".into(),
        label: "Page".into(),
        moderated: false,
        fields: vec![],
    }
}

async fn content(db: &PgPool) -> Content {
    let content = Content::new(db.clone()).unwrap();
    content.create_type(&page()).await.unwrap();
    content.create_type(&event()).await.unwrap();
    content
}

fn node(kind: &str, field: &str, value: FieldValue) -> Node {
    let mut node = Node::new(kind, None);
    node.title = "Title".into();
    node.fields.insert(field.into(), vec![value]);
    node
}

fn titled(kind: &str, title: &str) -> Node {
    let mut node = Node::new(kind, None);
    node.title = title.into();
    node
}

fn text(text: &str) -> FieldValue {
    FieldValue::Text(text.into())
}

fn link(url: &str) -> FieldValue {
    FieldValue::Link(LinkValue {
        url: url.into(),
        title: "Docs".into(),
    })
}

async fn refused(content: &Content, node: Node, field: &str) {
    let Err(Error::Invalid(errors)) = content.save(node, None).await else {
        panic!("{field} should have been refused");
    };
    assert!(
        errors.contains_key(&format!("fields.{field}")),
        "{errors:?}"
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn every_new_field_type_accepts_good_values(db: PgPool) {
    let content = content(&db).await;
    let other = content.save(titled("page", "Other"), None).await.unwrap();
    let mut node = Node::new("event", None);
    node.title = "Meetup".into();
    for (name, value) in [
        ("day", FieldValue::Date("2024-02-29".into())),
        ("start", FieldValue::DateTime("2026-12-04T10:30:00Z".into())),
        ("website", link("https://example.com/docs")),
        ("size", text("large")),
        ("contact", text("hello@example.com")),
        ("price", FieldValue::Float(12.5)),
        ("any", FieldValue::Ref(other)),
    ] {
        node.fields.insert(name.into(), vec![value]);
    }
    let id = content.save(node.clone(), None).await.unwrap();
    let saved = content.load(id).await.unwrap().unwrap();
    assert_eq!(saved.fields, node.fields);

    // Whole numbers are decimals too.
    let price = node_with("price", FieldValue::Int(3));
    content.save(price, None).await.unwrap();
}

fn node_with(field: &str, value: FieldValue) -> Node {
    node("event", field, value)
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn every_new_field_type_refuses_bad_values(db: PgPool) {
    let content = content(&db).await;
    for (name, value) in [
        ("day", FieldValue::Date("2026-02-30".into())),
        ("day", FieldValue::Date("2026-2-3".into())),
        ("day", text("2026-12-04")),
        ("start", FieldValue::DateTime("2026-12-04".into())),
        (
            "start",
            FieldValue::DateTime("2026-12-04T10:30:00+01:00".into()),
        ),
        ("start", FieldValue::DateTime("2026-02-30T10:30:00Z".into())),
        ("website", link("javascript:alert(1)")),
        ("website", link("//evil.example")),
        ("website", text("https://example.com")),
        ("size", text("huge")),
        ("size", FieldValue::Int(1)),
        ("contact", text("not an address")),
        ("contact", text("a@b")),
        ("price", text("12")),
        ("price", FieldValue::Bool(true)),
        ("any", text("1")),
        ("any", FieldValue::Ref(EntityId(987_654))),
    ] {
        refused(&content, node_with(name, value), name).await;
    }
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn content_references_keep_to_the_allowed_types_and_not_to_themselves(db: PgPool) {
    let content = content(&db).await;
    let page = content.save(titled("page", "A page"), None).await.unwrap();
    let event = content
        .save(titled("event", "An event"), None)
        .await
        .unwrap();

    // `related` only refers to events.
    refused(
        &content,
        node_with("related", FieldValue::Ref(page)),
        "related",
    )
    .await;
    let ok = node_with("related", FieldValue::Ref(event));
    content.save(ok, None).await.unwrap();

    let mut itself = content.load(event).await.unwrap().unwrap();
    itself
        .fields
        .insert("any".into(), vec![FieldValue::Ref(event)]);
    refused(&content, itself, "any").await;
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn content_references_are_indexed(db: PgPool) {
    let content = content(&db).await;
    let page = content.save(titled("page", "A page"), None).await.unwrap();
    let id = content
        .save(node_with("any", FieldValue::Ref(page)), None)
        .await
        .unwrap();
    let rows = sqlx::query_scalar::<_, i64>(
        "SELECT target_id FROM entity_ref WHERE entity_id = $1 AND field = 'any'",
    )
    .bind(id.0)
    .fetch_all(&db)
    .await
    .unwrap();
    assert_eq!(rows, [page.0]);

    // Deleting what is referred to removes the reference.
    let page = content.load(page).await.unwrap().unwrap();
    content.delete(&page).await.unwrap();
    let mut fields = content.load(id).await.unwrap().unwrap().fields;
    content.fit(&event(), &mut fields).await.unwrap();
    assert!(fields["any"].is_empty());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn removing_a_list_option_drops_the_values_that_used_it(db: PgPool) {
    let content = content(&db).await;
    let mut both = node("event", "size", text("small"));
    both.fields
        .insert("size".into(), vec![text("small"), text("large")]);
    let mut multiple = event();
    multiple.fields[3].multiple = true;
    content.update_type(&event(), &multiple).await.unwrap();
    let id = content.save(both, None).await.unwrap();

    let mut fewer = multiple.clone();
    fewer.fields[3].options = options(&["large"]);
    content.update_type(&multiple, &fewer).await.unwrap();
    let mut fields = content.load(id).await.unwrap().unwrap().fields;
    content.fit(&fewer, &mut fields).await.unwrap();
    assert_eq!(fields["size"], [text("large")]);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn list_options_and_content_types_are_checked(db: PgPool) {
    let content = content(&db).await;
    let check = |change: fn(&mut ContentType)| {
        let mut kind = event();
        change(&mut kind);
        kind
    };
    let broken = [
        (
            "fields.3.options",
            check(|kind| kind.fields[3].options = vec![]),
        ),
        (
            "fields.3.options",
            check(|kind| kind.fields[3].options = options(&["a", "a"])),
        ),
        (
            "fields.3.options",
            check(|kind| kind.fields[3].options = options(&["Not A Key"])),
        ),
        (
            "fields.3.options",
            check(|kind| kind.fields[3].options[0].label = " ".into()),
        ),
        (
            "fields.6.content_types",
            check(|kind| kind.fields[6].content_types = vec!["missing".into()]),
        ),
    ];
    for (field, kind) in broken {
        let Err(Error::Invalid(errors)) = kind.check(&content.field_types, &[], &[page()]) else {
            panic!("{field} should have been refused");
        };
        assert!(errors.contains_key(field), "{field}: {errors:?}");
    }
    // A type may refer to itself, or to another type that is imported with it.
    event().check(&content.field_types, &[], &[page()]).unwrap();
}

#[test]
fn stored_types_without_the_new_settings_still_load() {
    let old = r#"{"name":"body","label":"Body","field_type":"text"}"#;
    let field: FieldDefinition = serde_json::from_str(old).unwrap();
    assert!(field.options.is_empty() && field.content_types.is_empty());
    let json = serde_json::to_string(&field).unwrap();
    assert!(!json.contains("options") && !json.contains("content_types"));
}
