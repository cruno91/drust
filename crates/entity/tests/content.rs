#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use async_trait::async_trait;
use rustpal_auth::{
    Account, AccountPermissions, PermissionId, PermissionRegistry, Role, RoleId, Roles, User,
    UserId,
};
use rustpal_cache::{Cache, Snapshot};
use rustpal_core::{CacheMetadata, Entity, EventListener, FieldValue};
use rustpal_entity::{
    Content, ContentType, Error, FieldDefinition, Node, NodePresave, Operation, State, TypeContext,
    permissions,
};
use sqlx::PgPool;

fn article() -> ContentType {
    let field = |name: &str, field_type: &str, required| FieldDefinition {
        name: name.into(),
        label: name.into(),
        field_type: field_type.into(),
        required,
        multiple: false,
        vocabulary: None,
        options: vec![],
        content_types: vec![],
        image_style: None,
    };
    ContentType {
        preview_url: None,
        workflow: None,
        id: "article".into(),
        label: "Article".into(),
        fields: vec![
            field("body", "long_text", true),
            field("rating", "integer", false),
        ],
        ..Default::default()
    }
}

async fn content(db: &PgPool) -> Content {
    let content = Content::new(db.clone()).unwrap();
    content.create_type(&article()).await.unwrap();
    content
}

fn draft(title: &str) -> Node {
    let mut node = Node::new("article", None);
    node.title = title.into();
    node.fields
        .insert("body".into(), vec![FieldValue::Text("Hello".into())]);
    node
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn nodes_are_saved_and_found_by_alias(db: PgPool) {
    let content = content(&db).await;
    let mut node = draft("First");
    node.alias = Some("/first".into());
    let id = content.save(node, None).await.unwrap();

    let mut node = content.load_by_alias("/first").await.unwrap().unwrap();
    assert_eq!(node.id, Some(id));
    assert_eq!(node.field("body"), [FieldValue::Text("Hello".into())]);

    node.title = "Renamed".into();
    node.alias = Some("/renamed".into());
    content.save(node, None).await.unwrap();
    assert_eq!(content.load_by_alias("/first").await.unwrap(), None);
    assert_eq!(
        content
            .load_by_alias("/renamed")
            .await
            .unwrap()
            .unwrap()
            .title,
        "Renamed"
    );
    let revisions = sqlx::query_scalar::<_, i64>("SELECT count(*) FROM revision");
    assert_eq!(revisions.fetch_one(&db).await.unwrap(), 2);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn every_mistake_is_reported_and_nothing_is_saved(db: PgPool) {
    let content = content(&db).await;
    let mut node = Node::new("article", None);
    node.alias = Some("no slash".into());
    node.fields
        .insert("body".into(), vec![FieldValue::Text("  ".into())]);
    node.fields
        .insert("rating".into(), vec![FieldValue::Text("five".into())]);
    node.fields.insert("typo".into(), vec![]);
    let Err(Error::Invalid(errors)) = content.save(node, None).await else {
        panic!()
    };
    let fields: Vec<_> = errors.keys().map(String::as_str).collect();
    assert_eq!(
        fields,
        [
            "alias",
            "fields.body",
            "fields.rating",
            "fields.typo",
            "title"
        ]
    );

    let mut taken = draft("One");
    taken.alias = Some("/same".into());
    content.save(taken.clone(), None).await.unwrap();
    assert!(matches!(
        content.save(taken, None).await,
        Err(Error::Invalid(_))
    ));
    assert_eq!(content.recent(false, 10).await.unwrap().len(), 1);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn saving_over_a_newer_revision_is_refused(db: PgPool) {
    let content = content(&db).await;
    let id = content.save(draft("First"), None).await.unwrap();
    let opened = content.load(id).await.unwrap().unwrap();
    content.save(opened.clone(), None).await.unwrap();
    assert!(matches!(
        content.save(opened, None).await,
        Err(Error::Conflict)
    ));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn saving_and_deleting_invalidate_cached_pages(db: PgPool) {
    let content = content(&db).await;
    let id = content.save(draft("First"), None).await.unwrap();
    let cache = Cache::new(db.clone(), 10);
    for delete in [false, true] {
        let snapshot = Snapshot::take(&db).await.unwrap();
        let node = content.load(id).await.unwrap().unwrap();
        let tags = CacheMetadata::default().with_tag(node.cache_tag().unwrap());
        cache.set("page".into(), (), &tags, snapshot);
        assert!(cache.get("page").await.unwrap().is_some());
        if delete {
            content.delete(&node).await.unwrap();
        } else {
            content.save(node, None).await.unwrap();
        }
        assert!(cache.get("page").await.unwrap().is_none());
    }
    assert_eq!(content.load(id).await.unwrap(), None);
}

struct Shout;

#[async_trait]
impl EventListener<NodePresave> for Shout {
    async fn handle(&self, event: &mut NodePresave) -> rustpal_core::Result<()> {
        event.0.title = event.0.title.to_uppercase();
        Ok(())
    }
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn listeners_can_change_nodes_before_they_are_saved(db: PgPool) {
    let mut content = content(&db).await;
    content.presave.listen(0, Arc::new(Shout));
    let id = content.save(draft("quiet"), None).await.unwrap();
    assert_eq!(content.load(id).await.unwrap().unwrap().title, "QUIET");
}

fn allowed(granted: &[&'static str]) -> AccountPermissions {
    let mut defined = PermissionRegistry::default();
    for permission in permissions(&[article()], &[]) {
        defined.register(permission).unwrap();
    }
    let mut roles = Roles::default();
    let id = RoleId::new("tester").unwrap();
    roles.add(Role::new(id.clone(), "Tester")).unwrap();
    for permission in granted {
        roles
            .grant(&id, &PermissionId::new(permission), &defined)
            .unwrap();
    }
    roles.permissions_for(&Account::user(UserId(1), [id]))
}

#[test]
fn access_follows_ownership_and_publication() {
    use Operation::{Delete, Update, View};
    let me = Account::user(UserId(1), []);
    let mut mine = Node::new("article", Some(UserId(1)));
    let theirs = Node::new("article", Some(UserId(2)));
    let check = |node: &Node, operation, granted: &[&'static str]| {
        node.access(operation, &me, &allowed(granted)).is_allowed()
    };

    let own = [
        "access content",
        "edit own article content",
        "view own unpublished content",
    ];
    assert!(check(&mine, View, &own) && check(&mine, Update, &own));
    assert!(!check(&theirs, View, &own) && !check(&theirs, Update, &own));
    assert!(!check(&mine, Delete, &own));

    let any = ["access content", "edit any article content"];
    assert!(check(&theirs, View, &any) && check(&theirs, Update, &any));
    assert!(check(&theirs, Delete, &["bypass node access"]));

    mine.state = State::published();
    mine.published = true;
    assert!(check(&mine, View, &["access content"]));
    assert!(!check(&mine, View, &[]));
    assert!(!check(&mine, Update, &["edit any article content"]));
}

#[test]
fn creating_requires_permission_for_the_type() {
    assert!(
        article()
            .create_access(&allowed(&["access content", "create article content"]))
            .is_allowed()
    );
    assert!(
        !article()
            .create_access(&allowed(&["access content"]))
            .is_allowed()
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn content_types_can_change_without_breaking_their_content(db: PgPool) {
    let content = content(&db).await;
    let mut node = draft("First");
    node.fields
        .insert("rating".into(), vec![FieldValue::Int(5)]);
    let id = content.save(node, None).await.unwrap();

    let mut without_rating = article();
    without_rating.label = "News".into();
    without_rating.fields.pop();
    content
        .update_type(&article(), &without_rating)
        .await
        .unwrap();
    assert_eq!(
        content.content_type("article").await.unwrap(),
        without_rating
    );

    // The same name now means something else.
    let mut text_rating = article();
    text_rating.fields[1].field_type = "text".into();
    content
        .update_type(&without_rating, &text_rating)
        .await
        .unwrap();
    let mut fields = content.load(id).await.unwrap().unwrap().fields;
    content.fit(&text_rating, &mut fields).await.unwrap();
    assert_eq!(fields["body"], [FieldValue::Text("Hello".into())]);
    assert!(fields["rating"].is_empty());
    content.fit(&without_rating, &mut fields).await.unwrap();
    assert!(!fields.contains_key("rating"));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn unsafe_changes_to_content_types_are_refused(db: PgPool) {
    let content = content(&db).await;
    let mut other_type = article();
    other_type.fields[0].field_type = "integer".into();
    let Err(Error::Invalid(errors)) = content.update_type(&article(), &other_type).await else {
        panic!()
    };
    assert!(errors.contains_key("fields.0.field_type"));

    let mut renamed = article();
    renamed.label = "News".into();
    content.update_type(&article(), &renamed).await.unwrap();
    let outdated = content.update_type(&article(), &article()).await;
    assert!(matches!(outdated, Err(Error::Conflict)));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn history_keeps_every_version_of_one_node(db: PgPool) {
    let content = content(&db).await;
    let ada = User::create(&db, "ada", "correct horse", &[])
        .await
        .unwrap();
    let other = content.save(draft("Other"), None).await.unwrap();
    let id = content.save(draft("First"), Some(ada)).await.unwrap();
    let mut node = content.load(id).await.unwrap().unwrap();
    node.title = "Second".into();
    content.save(node, None).await.unwrap();

    let node = content.load(id).await.unwrap().unwrap();
    let history = content.history(&node).await.unwrap();
    let titles: Vec<_> = history
        .iter()
        .map(|revision| revision.node.title.as_str())
        .collect();
    assert_eq!(titles, ["Second", "First"]);
    assert_eq!(history[0].node, node);
    assert_eq!(history[1].author.as_deref(), Some("ada"));

    // A revision can only be reached through its own node.
    let other = content.load(other).await.unwrap().unwrap();
    assert_eq!(content.revision(&other, history[1].id).await.unwrap(), None);
}

#[test]
fn history_has_its_own_permissions() {
    use Operation::{Restore, Update, ViewHistory};
    let me = Account::user(UserId(1), []);
    let mut node = Node::new("article", None);
    node.state = State::published();
    node.published = true;
    let check = |operation, granted: &[&'static str]| {
        node.access(operation, &me, &allowed(granted)).is_allowed()
    };
    let edit = ["access content", "edit any article content"];
    assert!(check(Update, &edit) && !check(ViewHistory, &edit) && !check(Restore, &edit));
    assert!(check(
        ViewHistory,
        &["access content", "view all revisions"]
    ));
    assert!(!check(Restore, &["access content", "revert all revisions"]));
    assert!(check(Restore, &[edit[0], edit[1], "revert all revisions"]));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn media_fields_choose_among_the_image_styles(db: PgPool) {
    let content = content(&db).await;
    let mut with_style = article();
    with_style.fields.push(FieldDefinition {
        field_type: "media".into(),
        name: "photo".into(),
        image_style: Some("thumbnail".into()),
        ..article().fields[0].clone()
    });
    // The default styles exist from the start.
    content.update_type(&article(), &with_style).await.unwrap();
    let stored = content.content_type("article").await.unwrap();
    assert_eq!(stored.fields[2].image_style.as_deref(), Some("thumbnail"));

    let styles = ["thumbnail".to_owned()];
    let site = |image_styles| TypeContext {
        field_types: &content.field_types,
        vocabularies: &[],
        types: &[],
        image_styles,
        workflows: &[],
    };
    assert!(with_style.check(&site(&styles)).is_ok());
    let mut missing = with_style.clone();
    missing.fields[2].image_style = Some("gone".into());
    for (changed, styles) in [(&missing, &styles[..]), (&with_style, &[])] {
        let Err(Error::Invalid(errors)) = changed.check(&site(styles)) else {
            panic!()
        };
        assert!(errors.contains_key("fields.2.image_style"));
    }
    // Only media fields have a style.
    let mut text = with_style.clone();
    text.fields[2].field_type = "text".into();
    assert!(text.check(&site(&styles)).is_err());
    let Err(Error::Invalid(errors)) = content.update_type(&with_style, &missing).await else {
        panic!()
    };
    assert!(errors.contains_key("fields.2.image_style"));
}

async fn editor(
    db: &PgPool,
    name: &str,
    granted: &[&'static str],
) -> (Account, AccountPermissions) {
    let user = User::create(db, name, "correct horse", &[]).await.unwrap();
    let mut defined = PermissionRegistry::default();
    for permission in permissions(&[article()], &[]) {
        defined.register(permission).unwrap();
    }
    let mut roles = Roles::default();
    let id = RoleId::new("tester").unwrap();
    roles.add(Role::new(id.clone(), "Tester")).unwrap();
    for permission in granted {
        roles
            .grant(&id, &PermissionId::new(permission), &defined)
            .unwrap();
    }
    let account = Account::user(user, [id]);
    let permissions = roles.permissions_for(&account);
    (account, permissions)
}

const RESTORING: [&str; 4] = [
    "access content",
    "edit any article content",
    "view all revisions",
    "revert all revisions",
];

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_version_of_another_node_cannot_be_restored(db: PgPool) {
    let content = content(&db).await;
    let (account, permissions) = editor(&db, "ada", &RESTORING).await;
    let mut mine = draft("Mine");
    mine.alias = Some("/mine".into());
    let mine = content.save(mine, None).await.unwrap();
    let mut other = draft("Other");
    other
        .fields
        .insert("body".into(), vec![FieldValue::Text("Private".into())]);
    other.alias = Some("/other".into());
    let other = content.save(other, None).await.unwrap();
    let foreign = content
        .history(&content.load(other).await.unwrap().unwrap())
        .await
        .unwrap()[0]
        .id;

    let node = content.load(mine).await.unwrap().unwrap();
    let result = content
        .restore_as(node, foreign, &account, &permissions)
        .await;
    assert!(matches!(result, Err(Error::NotFound)), "{result:?}");
    let node = content.load(mine).await.unwrap().unwrap();
    assert_eq!(node.title, "Mine");
    assert_eq!(node.fields["body"], vec![FieldValue::Text("Hello".into())]);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn an_earlier_version_of_the_same_node_is_restored(db: PgPool) {
    let content = content(&db).await;
    let (account, permissions) = editor(&db, "ada", &RESTORING).await;
    let id = content.save(draft("First"), None).await.unwrap();
    let mut node = content.load(id).await.unwrap().unwrap();
    let first = node.revision.unwrap();
    node.title = "Second".into();
    content.save(node, None).await.unwrap();

    let node = content.load(id).await.unwrap().unwrap();
    content
        .restore_as(node.clone(), first, &account, &permissions)
        .await
        .unwrap();
    assert_eq!(content.load(id).await.unwrap().unwrap().title, "First");

    // Without the permission to restore, nothing happens.
    let (account, editing) = editor(&db, "bob", &RESTORING[..2]).await;
    let node = content.load(id).await.unwrap().unwrap();
    let result = content.restore_as(node, first, &account, &editing).await;
    assert!(matches!(result, Err(Error::Denied)), "{result:?}");
}
