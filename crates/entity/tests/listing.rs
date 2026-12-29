#![allow(clippy::unwrap_used)]

use std::collections::BTreeSet;

use rustpal_auth::{
    Account, AccountPermissions, PermissionId, PermissionRegistry, Role, RoleId, Roles, User,
    UserId,
};
use rustpal_core::EntityId;
use rustpal_entity::{
    Content, ContentQuery, ContentType, Error, FieldDefinition, Node, Operation, State, Vocabulary,
    permissions, visible_filter, workflow_permissions,
};
use sqlx::PgPool;

fn kind(id: &str, workflow: bool) -> ContentType {
    ContentType {
        preview_url: None,
        id: id.into(),
        label: id.into(),
        workflow: workflow.then(|| "editorial".to_owned()),
        fields: vec![],
        ..Default::default()
    }
}

struct Site {
    content: std::sync::Arc<Content>,
    me: UserId,
    other: UserId,
}

async fn site(db: &PgPool) -> Site {
    let content = std::sync::Arc::new(Content::new(db.clone()).unwrap());
    content.create_type(&kind("article", true)).await.unwrap();
    content.create_type(&kind("note", false)).await.unwrap();
    let me = User::create(db, "me", "correct horse", &[]).await.unwrap();
    let other = User::create(db, "other", "correct horse", &[])
        .await
        .unwrap();
    Site { content, me, other }
}

async fn viewer(site: &Site, granted: &[&str]) -> (Account, AccountPermissions) {
    viewer_as(site, granted, false).await
}

/// Someone logged in, or an anonymous visitor, with the permissions granted to
/// their role.
async fn viewer_as(
    site: &Site,
    granted: &[&str],
    anonymous: bool,
) -> (Account, AccountPermissions) {
    let types = site.content.types().await.unwrap();
    let workflows = site.content.workflows().await.unwrap();
    let mut defined = PermissionRegistry::default();
    for permission in permissions(&types, &[])
        .into_iter()
        .chain(workflow_permissions(&workflows))
    {
        defined.register(permission).unwrap();
    }
    let mut roles = Roles::default();
    let id = if anonymous {
        RoleId::anonymous()
    } else {
        let id = RoleId::new("tester").unwrap();
        roles.add(Role::new(id.clone(), "Tester")).unwrap();
        id
    };
    for permission in granted {
        roles
            .grant(&id, &PermissionId::from(permission.to_string()), &defined)
            .unwrap();
    }
    let account = if anonymous {
        Account::anonymous()
    } else {
        Account::user(site.me, [id])
    };
    let permissions = roles.permissions_for(&account);
    (account, permissions)
}

async fn add(site: &Site, kind: &str, title: &str, owner: UserId, states: &[&str]) -> EntityId {
    let mut node = Node::new(kind, Some(owner));
    node.title = title.into();
    node.state = State::new(states[0]);
    let id = site.content.save(node, None).await.unwrap();
    for state in &states[1..] {
        let mut node = site.content.load(id).await.unwrap().unwrap();
        node = site.content.latest(node).await.unwrap();
        node.state = State::new(*state);
        site.content.save(node, None).await.unwrap();
    }
    id
}

async fn listed(site: &Site, granted: &[&str], view: bool, query: &ContentQuery) -> Vec<i64> {
    let (account, permissions) = viewer(site, granted).await;
    let types = site.content.types().await.unwrap();
    let workflows = site.content.workflows().await.unwrap();
    let visible = visible_filter(view, &account, &permissions, &types, &workflows);
    let page = site.content.list(query, &visible).await.unwrap();
    page.nodes.iter().map(|node| node.id.unwrap().0).collect()
}

fn first_page() -> ContentQuery {
    ContentQuery {
        page: 1,
        ..ContentQuery::default()
    }
}

/// Every kind of content in every state that matters, owned by me and by
/// someone else.
async fn everything(site: &Site) {
    for (owner, name) in [(site.me, "mine"), (site.other, "theirs")] {
        for (states, label) in [
            (&["draft"][..], "draft"),
            (&["review"][..], "review"),
            (&["published"][..], "published"),
            (&["published", "archived"][..], "archived"),
        ] {
            add(site, "article", &format!("{name} {label}"), owner, states).await;
        }
        add(site, "note", &format!("{name} note"), owner, &["published"]).await;
        add(
            site,
            "note",
            &format!("{name} note draft"),
            owner,
            &["draft"],
        )
        .await;
    }
}

const SETS: [&[&str]; 10] = [
    &[],
    &["access content"],
    &["access content", "edit any article content"],
    &["access content", "edit own article content"],
    &[
        "access content",
        "edit own note content",
        "edit any article content",
    ],
    &["access content", "view own unpublished content"],
    &["access content", "view any unpublished content"],
    &["access content", "use editorial transition restore"],
    &[
        "access content",
        "use editorial transition publish",
        "edit own article content",
    ],
    &["bypass node access"],
];

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn the_list_agrees_with_the_access_check_for_every_node(db: PgPool) {
    let site = site(&db).await;
    everything(&site).await;
    let workflow = site.content.workflow("editorial").await.unwrap().unwrap();
    let all = site.content.recent(false, 100).await.unwrap();
    assert!(all.len() >= 12);
    for (granted, anonymous) in SETS
        .iter()
        .flat_map(|granted| [(*granted, false), (*granted, true)])
    {
        let (account, permissions) = viewer_as(&site, granted, anonymous).await;
        let types = site.content.types().await.unwrap();
        let workflows = site.content.workflows().await.unwrap();
        for view in [false, true] {
            let mut expected = BTreeSet::new();
            for node in &all {
                let wf = (node.content_type == "article").then_some(&workflow);
                // The list works on the newest version.
                let newest = site.content.latest(node.clone()).await.unwrap();
                let mut shown = newest.clone();
                shown.draft = None;
                let edit = shown
                    .access_in(Operation::Update, &account, &permissions, wf)
                    .is_allowed();
                let view_in = shown
                    .access_in(Operation::View, &account, &permissions, wf)
                    .is_allowed();
                // What a transition out of its state gives sight of is always listed.
                let held = account.id().is_some()
                    && wf.is_some_and(|wf| {
                        wf.states_viewable(&account, &permissions)
                            .contains(&shown.state)
                    });
                if edit || (view && view_in) || (view_in && held) {
                    expected.insert(node.id.unwrap().0);
                }
            }
            let visible = visible_filter(view, &account, &permissions, &types, &workflows);
            let page = site.content.list(&first_page(), &visible).await.unwrap();
            let found: BTreeSet<i64> = page.nodes.iter().map(|node| node.id.unwrap().0).collect();
            assert_eq!(
                found, expected,
                "{granted:?}, anonymous: {anonymous}, view: {view}"
            );
        }
    }
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn holding_a_transition_out_of_a_state_gives_sight_of_it_and_nothing_else(db: PgPool) {
    let site = site(&db).await;
    let archived = add(
        &site,
        "article",
        "Old",
        site.other,
        &["published", "archived"],
    )
    .await;
    let draft = add(&site, "article", "Wip", site.other, &["draft"]).await;
    let published = add(&site, "article", "Live", site.other, &["published"]).await;
    let granted = ["access content", "use editorial transition restore"];
    let (account, permissions) = viewer(&site, &granted).await;
    let workflow = site.content.workflow("editorial").await.unwrap().unwrap();
    let access = |node: &Node, operation| {
        node.access_in(operation, &account, &permissions, Some(&workflow))
            .is_allowed()
    };
    let old = site.content.load(archived).await.unwrap().unwrap();
    let wip = site.content.load(draft).await.unwrap().unwrap();
    assert!(access(&old, Operation::View));
    // Seeing the history also needs the permission for it.
    assert!(!access(&old, Operation::ViewHistory));
    assert!(!access(&old, Operation::Update));
    assert!(!access(&old, Operation::Delete));
    assert!(!access(&old, Operation::Restore));
    assert!(!access(&wip, Operation::View), "no transition leaves draft");
    // Without the workflow, nothing changes: other pages do not know it.
    assert!(
        !old.access(Operation::View, &account, &permissions)
            .is_allowed()
    );
    let ids = listed(&site, &granted, false, &first_page()).await;
    assert!(ids.contains(&archived.0));
    assert!(!ids.contains(&draft.0));
    // Published content is not listed for someone who cannot edit it.
    assert!(!ids.contains(&published.0));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn counts_and_pages_follow_what_the_visitor_may_edit(db: PgPool) {
    let site = site(&db).await;
    for index in 0..120 {
        add(
            &site,
            "article",
            &format!("Item {index}"),
            site.me,
            &["published"],
        )
        .await;
    }
    for index in 0..7 {
        add(&site, "note", &format!("Note {index}"), site.me, &["draft"]).await;
    }
    let granted = ["access content", "edit any article content"];
    let (account, permissions) = viewer(&site, &granted).await;
    let types = site.content.types().await.unwrap();
    let workflows = site.content.workflows().await.unwrap();
    let visible = visible_filter(false, &account, &permissions, &types, &workflows);
    let query = |page| ContentQuery {
        page,
        ..ContentQuery::default()
    };
    let one = site.content.list(&query(1), &visible).await.unwrap();
    assert_eq!((one.total, one.pages, one.nodes.len()), (120, 3, 50));
    let last = site.content.list(&query(3), &visible).await.unwrap();
    assert_eq!(last.nodes.len(), 20);
    // A page far beyond the end is the last one.
    let beyond = site.content.list(&query(99), &visible).await.unwrap();
    assert_eq!((beyond.page, beyond.nodes.len()), (3, 20));
    // The editor of articles neither sees nor counts note drafts.
    assert!(one.nodes.iter().all(|node| node.content_type == "article"));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn titles_are_matched_as_plain_text_and_filters_combine(db: PgPool) {
    let site = site(&db).await;
    add(&site, "article", "Half 100% done", site.me, &["published"]).await;
    add(&site, "article", "Half 1000 done", site.me, &["published"]).await;
    add(&site, "note", "HALF a note", site.me, &["published"]).await;
    let granted = ["bypass node access"];
    let query = |text: &str, types: &[&str], state: Option<&str>| ContentQuery {
        text: Some(text.into()),
        types: types.iter().map(|id| (*id).to_owned()).collect(),
        state: state.map(State::new),
        page: 1,
    };
    assert_eq!(
        listed(&site, &granted, false, &query("100%", &[], None))
            .await
            .len(),
        1
    );
    assert_eq!(
        listed(&site, &granted, false, &query("half", &[], None))
            .await
            .len(),
        3
    );
    assert_eq!(
        listed(&site, &granted, false, &query("half", &["note"], None))
            .await
            .len(),
        1
    );
    assert_eq!(
        listed(&site, &granted, false, &query("half", &[], Some("draft")))
            .await
            .len(),
        0
    );
    assert_eq!(
        listed(&site, &granted, false, &query("_", &[], None))
            .await
            .len(),
        0
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn history_is_paged_and_hides_versions_that_cannot_be_seen(db: PgPool) {
    let site = site(&db).await;
    let id = add(&site, "note", "Busy", site.me, &["published"]).await;
    for index in 0..59 {
        let mut node = site.content.load(id).await.unwrap().unwrap();
        node.title = format!("Busy {index}");
        // Every third version is an unpublished draft.
        node.state = State::new(if index % 3 == 0 { "draft" } else { "published" });
        node.published = node.state == State::published();
        site.content.save(node, None).await.unwrap();
    }
    let node = site.content.load(id).await.unwrap().unwrap();
    let (first, page, pages) = site
        .content
        .history_page(&node, 1, true, &[])
        .await
        .unwrap();
    assert_eq!((first.len(), page, pages), (50, 1, 2));
    let (second, ..) = site
        .content
        .history_page(&node, 2, true, &[])
        .await
        .unwrap();
    assert_eq!(second.len(), 10);
    assert!(first[49].id > second[0].id);
    let (visible, _, pages) = site
        .content
        .history_page(&node, 1, false, &[])
        .await
        .unwrap();
    assert!(visible.iter().all(|revision| revision.node.published));
    assert_eq!(pages, 1);
    assert_eq!(visible.len(), 60 - 20);
}

fn referring(id: &str, field: FieldDefinition) -> ContentType {
    ContentType {
        preview_url: None,
        id: id.into(),
        label: id.into(),
        workflow: None,
        fields: vec![field],
        ..Default::default()
    }
}

fn field(field_type: &str) -> FieldDefinition {
    FieldDefinition {
        name: "ref".into(),
        label: "Ref".into(),
        field_type: field_type.into(),
        ..FieldDefinition::default()
    }
}

async fn refused(result: rustpal_entity::Result<()>) -> String {
    let Err(Error::Invalid(errors)) = result else {
        panic!("it should have been refused")
    };
    errors["form"].clone()
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_content_type_in_use_is_refused_and_an_unused_one_goes_with_its_permissions(db: PgPool) {
    let site = site(&db).await;
    let content = &site.content;
    // Content.
    add(&site, "note", "Hello", site.me, &["published"]).await;
    let message = refused(content.delete_type("note").await).await;
    assert!(message.contains("1 piece of content"), "{message}");
    // A field of another type that refers to it.
    let mut reference = field("content");
    reference.content_types = vec!["gadget".into()];
    content.create_type(&kind("gadget", false)).await.unwrap();
    content
        .create_type(&referring("holder", reference))
        .await
        .unwrap();
    let message = refused(content.delete_type("gadget").await).await;
    assert!(message.contains("holder"), "{message}");
    // A view.
    sqlx::query!(
        "INSERT INTO config (name, data) VALUES ('view.gizmos', '{\"content_type\": \"widget\"}')"
    )
    .execute(&db)
    .await
    .unwrap();
    content.create_type(&kind("widget", false)).await.unwrap();
    let message = refused(content.delete_type("widget").await).await;
    assert!(message.contains("the view gizmos"), "{message}");
    // A profile field.
    content.create_type(&kind("person", false)).await.unwrap();
    sqlx::query!(
        "UPDATE config SET data = '{\"fields\": [{\"name\": \"p\", \"content_types\": [\"person\"]}]}' WHERE name = 'accounts'"
    )
    .execute(&db)
    .await
    .unwrap();
    let message = refused(content.delete_type("person").await).await;
    assert!(message.contains("account settings"), "{message}");
    // Nothing uses this one, and roles lose its permissions.
    content.create_type(&kind("spare", false)).await.unwrap();
    sqlx::query!("INSERT INTO role_permissions (role_id, permission) VALUES ('authenticated', 'edit any spare content'), ('authenticated', 'access content')")
        .execute(&db)
        .await
        .unwrap();
    content.delete_type("spare").await.unwrap();
    assert!(content.content_type("spare").await.is_err());
    let left = sqlx::query_scalar!(
        "SELECT permission FROM role_permissions WHERE role_id = 'authenticated'"
    )
    .fetch_all(&db)
    .await
    .unwrap();
    assert!(left.contains(&"access content".to_owned()));
    assert!(!left.contains(&"edit any spare content".to_owned()));
    assert!(matches!(
        content.delete_type("spare").await,
        Err(Error::NotFound)
    ));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_vocabulary_with_terms_or_fields_is_refused_and_an_unused_one_is_deleted(db: PgPool) {
    let site = site(&db).await;
    let content = &site.content;
    let vocabulary = |id: &str| Vocabulary {
        id: id.into(),
        label: id.into(),
    };
    content
        .create_vocabulary(&vocabulary("tags"))
        .await
        .unwrap();
    content
        .create_vocabulary(&vocabulary("places"))
        .await
        .unwrap();
    content
        .create_vocabulary(&vocabulary("spare"))
        .await
        .unwrap();
    let tags = content.vocabulary("tags").await.unwrap();
    content.add_term(&tags, "Rust").await.unwrap();
    let message = refused(content.delete_vocabulary("tags").await).await;
    assert!(message.contains("1 term"), "{message}");
    let mut places = field("term");
    places.vocabulary = Some("places".into());
    content
        .create_type(&referring("trip", places))
        .await
        .unwrap();
    let message = refused(content.delete_vocabulary("places").await).await;
    assert!(message.contains("trip"), "{message}");
    sqlx::query!("INSERT INTO role_permissions (role_id, permission) VALUES ('authenticated', 'manage terms in spare')")
        .execute(&db)
        .await
        .unwrap();
    content.delete_vocabulary("spare").await.unwrap();
    assert!(content.vocabulary("spare").await.is_err());
    let left = sqlx::query_scalar!(
        "SELECT permission FROM role_permissions WHERE permission = 'manage terms in spare'"
    )
    .fetch_all(&db)
    .await
    .unwrap();
    assert!(left.is_empty());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn anonymous_visitors_gain_nothing_from_a_transition_permission(db: PgPool) {
    let site = site(&db).await;
    let id = add(
        &site,
        "article",
        "Old",
        site.other,
        &["published", "archived"],
    )
    .await;
    let granted = ["access content", "use editorial transition restore"];
    let (account, permissions) = viewer_as(&site, &granted, true).await;
    let workflow = site.content.workflow("editorial").await.unwrap().unwrap();
    let node = site.content.load(id).await.unwrap().unwrap();
    assert!(
        !node
            .access_in(Operation::View, &account, &permissions, Some(&workflow))
            .is_allowed()
    );
    // The same grant to someone logged in does give sight of it.
    let (account, permissions) = viewer_as(&site, &granted, false).await;
    assert!(
        node.access_in(Operation::View, &account, &permissions, Some(&workflow))
            .is_allowed()
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_type_that_a_block_shows_on_cannot_be_deleted(db: PgPool) {
    let site = site(&db).await;
    sqlx::query!(
        "INSERT INTO config (name, data) VALUES ('blocks', $1) ON CONFLICT (name) DO UPDATE SET data = $1",
        serde_json::json!([{ "title": "Related", "region": "sidebar", "block_type": "text",
            "settings": {}, "show": { "paths": [], "content_types": ["note"], "roles": [] } }])
    )
    .execute(&db)
    .await
    .unwrap();
    let message = refused(site.content.delete_type("note").await).await;
    assert!(message.contains("the block Related"), "{message}");
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn saving_content_waits_for_a_type_that_is_being_deleted(db: PgPool) {
    let site = site(&db).await;
    // A deletion in progress holds the type's configuration.
    let mut deleting = db.begin().await.unwrap();
    sqlx::query!("SELECT name FROM config WHERE name = 'content_type.note' FOR UPDATE")
        .fetch_one(&mut *deleting)
        .await
        .unwrap();
    let content = std::sync::Arc::clone(&site.content);
    let saving = tokio::spawn(async move {
        let mut node = Node::new("note", None);
        node.title = "Late".into();
        node.state = State::published();
        content.save(node, None).await
    });
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert!(
        !saving.is_finished(),
        "the save should wait for the deletion"
    );
    sqlx::query!("DELETE FROM config WHERE name = 'content_type.note'")
        .execute(&mut *deleting)
        .await
        .unwrap();
    deleting.commit().await.unwrap();
    assert!(matches!(saving.await.unwrap(), Err(Error::UnknownType(_))));
    let nodes = sqlx::query_scalar!("SELECT count(*) FROM entity WHERE bundle = 'note'")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(nodes, Some(0));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn deleting_a_type_waits_for_content_being_saved_and_then_counts_it(db: PgPool) {
    let site = site(&db).await;
    // A save in progress holds the type's configuration for sharing, and has
    // added its node.
    let mut saving = db.begin().await.unwrap();
    sqlx::query!("SELECT name FROM config WHERE name = 'content_type.note' FOR SHARE")
        .fetch_one(&mut *saving)
        .await
        .unwrap();
    let content = std::sync::Arc::clone(&site.content);
    let deleting = tokio::spawn(async move { content.delete_type("note").await });
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert!(
        !deleting.is_finished(),
        "the deletion should wait for the save"
    );
    sqlx::query!("INSERT INTO entity (entity_type, bundle) VALUES ('node', 'note')")
        .execute(&mut *saving)
        .await
        .unwrap();
    saving.commit().await.unwrap();
    let message = refused(deleting.await.unwrap()).await;
    assert!(message.contains("1 piece of content"), "{message}");
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn saving_a_type_waits_for_a_vocabulary_that_is_being_deleted(db: PgPool) {
    let site = site(&db).await;
    site.content
        .create_vocabulary(&Vocabulary {
            id: "places".into(),
            label: "Places".into(),
        })
        .await
        .unwrap();
    let mut deleting = db.begin().await.unwrap();
    sqlx::query!("SELECT name FROM config WHERE name = 'vocabulary.places' FOR UPDATE")
        .fetch_one(&mut *deleting)
        .await
        .unwrap();
    let content = std::sync::Arc::clone(&site.content);
    let saving = tokio::spawn(async move {
        let mut places = field("term");
        places.vocabulary = Some("places".into());
        content.create_type(&referring("trip", places)).await
    });
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert!(
        !saving.is_finished(),
        "the save should wait for the deletion"
    );
    sqlx::query!("DELETE FROM config WHERE name = 'vocabulary.places'")
        .execute(&mut *deleting)
        .await
        .unwrap();
    deleting.commit().await.unwrap();
    assert!(matches!(saving.await.unwrap(), Err(Error::Invalid(_))));
}
