#![allow(clippy::unwrap_used)]

use rustpal_core::{EntityId, FieldValue};
use rustpal_entity::{Content, ContentType, Error, FieldDefinition, Node, Vocabulary};
use sqlx::PgPool;

fn vocabulary(id: &str) -> Vocabulary {
    Vocabulary {
        id: id.into(),
        label: id.into(),
    }
}

fn article() -> ContentType {
    ContentType {
        id: "article".into(),
        label: "Article".into(),
        fields: vec![FieldDefinition {
            name: "tags".into(),
            label: "Tags".into(),
            field_type: "term".into(),
            required: false,
            multiple: true,
            vocabulary: Some("tags".into()),
        }],
    }
}

async fn content(db: &PgPool) -> Content {
    let content = Content::new(db.clone()).unwrap();
    content
        .create_vocabulary(&vocabulary("tags"))
        .await
        .unwrap();
    content
        .create_vocabulary(&vocabulary("places"))
        .await
        .unwrap();
    content.create_type(&article()).await.unwrap();
    content
}

fn tagged(title: &str, terms: &[EntityId]) -> Node {
    let mut node = Node::new("article", None);
    node.title = title.into();
    node.published = true;
    node.fields.insert(
        "tags".into(),
        terms.iter().copied().map(FieldValue::Ref).collect(),
    );
    node
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn content_is_found_by_its_terms(db: PgPool) {
    let content = content(&db).await;
    let rust = content.add_term(&vocabulary("tags"), "Rust").await.unwrap();
    let web = content.add_term(&vocabulary("tags"), "Web").await.unwrap();
    let id = content
        .save(tagged("Both", &[rust, web]), None)
        .await
        .unwrap();
    content.save(tagged("One", &[web]), None).await.unwrap();
    let mut draft = tagged("Draft", &[web]);
    draft.published = false;
    content.save(draft, None).await.unwrap();

    let [rust, web] = [
        content.term(rust).await.unwrap(),
        content.term(web).await.unwrap(),
    ];
    let titles = async |term| {
        let nodes = content.tagged(term, 10).await.unwrap();
        nodes.into_iter().map(|node| node.title).collect::<Vec<_>>()
    };
    assert_eq!(titles(&web).await, ["One", "Both"]);
    assert_eq!(titles(&rust).await, ["Both"]);

    let mut node = content.load(id).await.unwrap().unwrap();
    node.fields.remove("tags");
    content.save(node, None).await.unwrap();
    assert!(titles(&rust).await.is_empty());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn removing_and_restoring_a_field_updates_what_is_found(db: PgPool) {
    let content = content(&db).await;
    let id = content.add_term(&vocabulary("tags"), "Rust").await.unwrap();
    let term = content.term(id).await.unwrap();
    content.save(tagged("First", &[id]), None).await.unwrap();

    let mut without_tags = article();
    without_tags.fields.clear();
    content
        .update_type(&article(), &without_tags)
        .await
        .unwrap();
    assert!(content.tagged(&term, 10).await.unwrap().is_empty());
    content
        .update_type(&without_tags, &article())
        .await
        .unwrap();
    assert_eq!(content.tagged(&term, 10).await.unwrap().len(), 1);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn only_terms_of_the_right_vocabulary_are_accepted(db: PgPool) {
    let content = content(&db).await;
    let place = content
        .add_term(&vocabulary("places"), "Oslo")
        .await
        .unwrap();
    let other_node = content.save(tagged("First", &[]), None).await.unwrap();
    for wrong in [place, other_node, EntityId(999)] {
        let result = content.save(tagged("Second", &[wrong]), None).await;
        assert!(
            matches!(result, Err(Error::Invalid(errors)) if errors.contains_key("fields.tags"))
        );
    }

    let mut unknown = article();
    unknown.id = "page".into();
    unknown.fields[0].vocabulary = Some("missing".into());
    assert!(matches!(
        content.create_type(&unknown).await,
        Err(Error::Invalid(_))
    ));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn deleted_terms_disappear_from_content(db: PgPool) {
    let content = content(&db).await;
    let keep = content.add_term(&vocabulary("tags"), "Keep").await.unwrap();
    let delete = content
        .add_term(&vocabulary("tags"), "Delete")
        .await
        .unwrap();
    let id = content
        .save(tagged("First", &[keep, delete]), None)
        .await
        .unwrap();
    content
        .delete_term(&content.term(delete).await.unwrap())
        .await
        .unwrap();

    let mut node = content.load(id).await.unwrap().unwrap();
    let terms = content.fit(&article(), &mut node.fields).await.unwrap();
    assert_eq!(terms.len(), 1);
    assert_eq!(node.fields["tags"], [FieldValue::Ref(keep)]);
    content.save(node, None).await.unwrap();
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn term_names_are_unique_in_their_vocabulary(db: PgPool) {
    let content = content(&db).await;
    let tags = vocabulary("tags");
    let rust = content.add_term(&tags, " Rust ").await.unwrap();
    let web = content.add_term(&tags, "Web").await.unwrap();
    assert!(matches!(
        content.add_term(&tags, "rust").await,
        Err(Error::Invalid(_))
    ));
    assert!(matches!(
        content.add_term(&tags, " ").await,
        Err(Error::Invalid(_))
    ));
    content
        .add_term(&vocabulary("places"), "Rust")
        .await
        .unwrap();

    let [rust, web] = [
        content.term(rust).await.unwrap(),
        content.term(web).await.unwrap(),
    ];
    assert!(matches!(
        content.rename_term(&web, "RUST").await,
        Err(Error::Invalid(_))
    ));
    content.rename_term(&rust, "RUST").await.unwrap();
    let names: Vec<_> = content
        .terms("tags")
        .await
        .unwrap()
        .into_iter()
        .map(|term| term.name)
        .collect();
    assert_eq!(names, ["RUST", "Web"]);
}
