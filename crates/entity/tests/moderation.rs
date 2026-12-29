#![allow(clippy::unwrap_used)]

use rustpal_core::EntityId;
use rustpal_entity::{Content, ContentType, Error, Node, State};
use sqlx::PgPool;

fn page(moderated: bool) -> ContentType {
    ContentType {
        preview_url: None,
        id: "page".into(),
        label: "Page".into(),
        workflow: moderated.then(|| "editorial".to_owned()),
        fields: vec![],
        ..Default::default()
    }
}

async fn content(db: &PgPool) -> Content {
    let content = Content::new(db.clone()).unwrap();
    content.create_type(&page(true)).await.unwrap();
    content
}

async fn live(content: &Content, id: EntityId) -> Node {
    content.load(id).await.unwrap().unwrap()
}

async fn latest(content: &Content, id: EntityId) -> Node {
    content.latest(live(content, id).await).await.unwrap()
}

async fn published(content: &Content) -> EntityId {
    let mut node = Node::new("page", None);
    node.title = "Live".into();
    node.alias = Some("/live".into());
    node.state = State::published();
    content.save(node, None).await.unwrap()
}

async fn change(content: &Content, id: EntityId, title: &str, state: State) {
    let mut node = latest(content, id).await;
    node.title = title.into();
    node.state = state;
    content.save(node, None).await.unwrap();
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn drafts_wait_beside_the_live_page(db: PgPool) {
    let content = content(&db).await;
    let id = published(&content).await;
    let mut draft = latest(&content, id).await;
    draft.title = "New".into();
    draft.alias = Some("/new".into());
    draft.state = State::draft();
    content.save(draft, None).await.unwrap();
    change(&content, id, "Newer", State::new("review")).await;

    let node = live(&content, id).await;
    assert_eq!(
        (node.title.as_str(), node.state),
        ("Live", State::published())
    );
    assert_eq!(node.draft.unwrap().state, State::new("review"));
    assert!(content.load_by_alias("/new").await.unwrap().is_none());
    assert_eq!(content.recent(true, 10).await.unwrap()[0].title, "Live");

    change(&content, id, "Newest", State::published()).await;
    let node = content.load_by_alias("/new").await.unwrap().unwrap();
    assert_eq!((node.title.as_str(), node.draft), ("Newest", None));
    assert!(content.load_by_alias("/live").await.unwrap().is_none());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn unpublished_content_has_one_version(db: PgPool) {
    let content = content(&db).await;
    let id = published(&content).await;
    change(&content, id, "Offline", State::new("archived")).await;
    assert!(!live(&content, id).await.is_published());
    change(&content, id, "Again", State::draft()).await;
    let node = live(&content, id).await;
    assert_eq!(
        (node.title.as_str(), node.state, node.draft),
        ("Again", State::draft(), None)
    );

    let mut draft = latest(&content, id).await;
    draft.state = State::new("archived");
    assert!(matches!(
        content.save(draft, None).await,
        Err(Error::Invalid(_))
    ));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_newer_draft_is_not_overwritten(db: PgPool) {
    let content = content(&db).await;
    let id = published(&content).await;
    let opened = latest(&content, id).await;
    change(&content, id, "Draft", State::draft()).await;
    assert!(matches!(
        content.save(opened, None).await,
        Err(Error::Conflict)
    ));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn drafts_cannot_take_a_path_that_is_in_use(db: PgPool) {
    let content = content(&db).await;
    let id = published(&content).await;
    let mut other = Node::new("page", None);
    other.title = "Other".into();
    other.alias = Some("/other".into());
    content.save(other, None).await.unwrap();
    let mut draft = latest(&content, id).await;
    draft.alias = Some("/other".into());
    draft.state = State::draft();
    let result = content.save(draft, None).await;
    assert!(matches!(result, Err(Error::Invalid(errors)) if errors.contains_key("alias")));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn moderation_can_be_turned_off_while_a_draft_waits(db: PgPool) {
    let content = content(&db).await;
    let id = published(&content).await;
    change(&content, id, "Draft", State::draft()).await;
    content
        .update_type(&page(true), &page(false))
        .await
        .unwrap();

    let mut node = live(&content, id).await;
    node.title = "Direct".into();
    content.save(node, None).await.unwrap();
    let node = live(&content, id).await;
    assert_eq!((node.title.as_str(), node.draft.as_ref()), ("Direct", None));
    let mut review = node;
    review.state = State::new("review");
    assert!(matches!(
        content.save(review, None).await,
        Err(Error::Invalid(_))
    ));
}
