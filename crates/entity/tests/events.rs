#![allow(clippy::unwrap_used)]

use rustpal_core::{ContentEvent, ContentEventKind as Kind};
use rustpal_entity::{
    CONTENT_EVENT_JOB, Content, ContentType, Error, Node, State, Transition, Workflow,
    WorkflowState,
};
use sqlx::PgPool;

fn page(workflow: Option<&str>) -> ContentType {
    ContentType {
        preview_url: None,
        id: "page".into(),
        label: "Page".into(),
        workflow: workflow.map(str::to_owned),
        fields: vec![],
        ..Default::default()
    }
}

async fn site(db: &PgPool) -> Content {
    let content = Content::new(db.clone()).unwrap();
    content.create_type(&page(None)).await.unwrap();
    content
}

fn node(title: &str, state: State) -> Node {
    let mut node = Node::new("page", None);
    node.title = title.into();
    node.state = state;
    node
}

/// The events that are waiting, oldest first.
async fn events(db: &PgPool) -> Vec<ContentEvent> {
    let payloads = sqlx::query_scalar!(
        "SELECT payload FROM jobs WHERE kind = $1 ORDER BY id",
        CONTENT_EVENT_JOB
    )
    .fetch_all(db)
    .await
    .unwrap();
    payloads
        .into_iter()
        .map(|payload| serde_json::from_value(payload).unwrap())
        .collect()
}

async fn kinds(db: &PgPool) -> Vec<(Kind, bool)> {
    events(db)
        .await
        .iter()
        .map(|event| (event.kind, event.live))
        .collect()
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_save_that_is_rolled_back_emits_nothing(db: PgPool) {
    let content = site(&db).await;
    let id = content
        .save(node("A", State::published()), None)
        .await
        .unwrap();
    let before = events(&db).await.len();
    // The node was changed by someone else, so the save fails.
    let mut stale = content.load(id).await.unwrap().unwrap();
    content.save(stale.clone(), None).await.unwrap();
    stale.title = "B".into();
    assert!(matches!(
        content.save(stale, None).await,
        Err(Error::Conflict)
    ));
    assert_eq!(events(&db).await.len(), before + 1);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn saving_publishing_and_unpublishing_emit_their_kinds(db: PgPool) {
    let content = site(&db).await;
    let id = content.save(node("A", State::draft()), None).await.unwrap();
    let mut live = content.load(id).await.unwrap().unwrap();
    live.title = "B".into();
    content.save(live, None).await.unwrap();

    let mut live = content.load(id).await.unwrap().unwrap();
    live.state = State::published();
    content.save(live, None).await.unwrap();

    let mut live = content.load(id).await.unwrap().unwrap();
    live.title = "C".into();
    content.save(live, None).await.unwrap();

    let mut live = content.load(id).await.unwrap().unwrap();
    live.state = State::draft();
    content.save(live, None).await.unwrap();

    let kinds: Vec<_> = kinds(&db).await.into_iter().map(|(kind, _)| kind).collect();
    assert_eq!(
        kinds,
        [
            Kind::Created,
            Kind::Updated,
            Kind::Published,
            Kind::Updated,
            Kind::Unpublished
        ]
    );
    let all = events(&db).await;
    assert!(all.iter().all(|event| event.entity == id));
    assert!(all.iter().all(|event| event.content_type == "page"));
    assert!(all.iter().all(|event| event.revision.is_some()));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_draft_beside_the_live_version_is_an_update_that_is_not_live(db: PgPool) {
    let state = |id: &str, published, live| WorkflowState {
        id: id.into(),
        label: id.into(),
        published,
        live,
    };
    let workflow = Workflow {
        id: "simple".into(),
        label: "Simple".into(),
        initial: "draft".into(),
        states: vec![state("draft", false, false), state("published", true, true)],
        transitions: vec![
            Transition {
                id: "create_draft".into(),
                label: "Draft".into(),
                from: vec!["draft".into(), "published".into()],
                to: "draft".into(),
            },
            Transition {
                id: "publish".into(),
                label: "Publish".into(),
                from: vec!["draft".into(), "published".into()],
                to: "published".into(),
            },
        ],
    };
    let content = Content::new(db.clone()).unwrap();
    content.create_workflow(&workflow).await.unwrap();
    content.create_type(&page(Some("simple"))).await.unwrap();

    let id = content
        .save(node("A", State::new("published")), None)
        .await
        .unwrap();
    let live = content.load(id).await.unwrap().unwrap();
    let mut draft = content.latest(live).await.unwrap();
    draft.state = State::new("draft");
    content.save(draft, None).await.unwrap();

    let live = content.load(id).await.unwrap().unwrap();
    let mut publish = content.latest(live).await.unwrap();
    publish.state = State::new("published");
    content.save(publish, None).await.unwrap();

    assert_eq!(
        kinds(&db).await,
        [
            (Kind::Created, true),
            (Kind::Updated, false),
            // The page was published all along, so it is not newly published.
            (Kind::Updated, true)
        ]
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn deleting_emits_the_uuid_and_deleting_nothing_emits_nothing(db: PgPool) {
    let content = site(&db).await;
    let id = content
        .save(node("A", State::published()), None)
        .await
        .unwrap();
    let uuid = sqlx::query_scalar!(
        r#"SELECT uuid::text AS "uuid!" FROM entity WHERE id = $1"#,
        id.0
    )
    .fetch_one(&db)
    .await
    .unwrap();
    let saved = content.load(id).await.unwrap().unwrap();
    content.delete(&saved).await.unwrap();
    content.delete(&saved).await.unwrap();

    let all = events(&db).await;
    assert_eq!(all.len(), 2);
    assert_eq!(all[1].kind, Kind::Deleted);
    assert_eq!(all[1].uuid, uuid);
    assert_eq!(all[1].revision, None);
}
