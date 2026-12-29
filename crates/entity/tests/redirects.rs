#![allow(clippy::unwrap_used)]

use rustpal_auth::{
    Account, AccountPermissions, PermissionId, PermissionRegistry, Role, RoleId, Roles, User,
};
use rustpal_core::{FieldValue, ReservedPaths};
use rustpal_entity::{Content, ContentType, FieldDefinition, Node, permissions};
use sqlx::PgPool;

async fn content(db: &PgPool) -> Content {
    let content = Content::new(db.clone())
        .unwrap()
        .with_reserved_paths(ReservedPaths::new(["/admin/{*rest}", "/weather"]).unwrap());
    let body = FieldDefinition {
        name: "body".into(),
        label: "Body".into(),
        field_type: "long_text".into(),
        ..Default::default()
    };
    let article = ContentType {
        id: "article".into(),
        label: "Article".into(),
        workflow: None,
        fields: vec![body],
        ..Default::default()
    };
    content.create_type(&article).await.unwrap();
    content
}

fn node(title: &str, alias: &str) -> Node {
    let mut node = Node::new("article", None);
    node.title = title.into();
    node.alias = Some(alias.into());
    node.fields
        .insert("body".into(), vec![FieldValue::Text("Hello".into())]);
    node
}

async fn move_to(content: &Content, path: &str, alias: &str) {
    let mut node = content.load_by_alias(path).await.unwrap().unwrap();
    node.alias = Some(alias.into());
    content.save(node, None).await.unwrap();
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_changed_path_leaves_a_permanent_redirect_from_the_old_one(db: PgPool) {
    let content = content(&db).await;
    content.save(node("A", "/a"), None).await.unwrap();
    move_to(&content, "/a", "/b").await;
    let found = content.redirect_at("/a").await.unwrap().unwrap();
    assert_eq!((found.location.as_str(), found.status), ("/b", 301));
    assert_eq!(content.redirect_at("/b").await.unwrap(), None);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn the_oldest_path_leads_straight_to_the_current_one(db: PgPool) {
    let content = content(&db).await;
    content.save(node("A", "/a"), None).await.unwrap();
    move_to(&content, "/a", "/b").await;
    move_to(&content, "/b", "/c").await;
    for old in ["/a", "/b"] {
        assert_eq!(
            content.redirect_at(old).await.unwrap().unwrap().location,
            "/c"
        );
    }
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn going_back_to_an_old_path_ends_its_redirect(db: PgPool) {
    let content = content(&db).await;
    content.save(node("A", "/a"), None).await.unwrap();
    move_to(&content, "/a", "/b").await;
    move_to(&content, "/b", "/a").await;
    assert_eq!(content.redirect_at("/a").await.unwrap(), None);
    assert_eq!(
        content.redirect_at("/b").await.unwrap().unwrap().location,
        "/a"
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn new_content_cannot_take_the_old_path_of_other_content(db: PgPool) {
    let content = content(&db).await;
    content.save(node("A", "/a"), None).await.unwrap();
    move_to(&content, "/a", "/b").await;
    let refused = content.save(node("New", "/a"), None).await.unwrap_err();
    assert!(
        refused.to_string().contains("A redirect uses this path"),
        "{refused}"
    );
    assert_eq!(
        content.redirect_at("/a").await.unwrap().unwrap().location,
        "/b"
    );
}

async fn account_for(db: &PgPool, granted: &[&'static str]) -> (Account, AccountPermissions) {
    let user = User::create(db, "ada", "correct horse", &[]).await.unwrap();
    let article = ContentType {
        id: "article".into(),
        label: "Article".into(),
        ..Default::default()
    };
    let mut defined = PermissionRegistry::default();
    for permission in permissions(&[article], &[]) {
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

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn an_editor_cannot_take_a_path_that_a_redirect_uses(db: PgPool) {
    let content = content(&db).await;
    content
        .add_redirect("/partner", "https://partner.example/offer", 301, None, true)
        .await
        .unwrap();
    let (editor, rules) = account_for(&db, &[]).await;
    let refused = content
        .save_as(node("Partner", "/partner"), &editor, &rules, "")
        .await
        .unwrap_err();
    assert!(
        refused.to_string().contains("A redirect uses this path"),
        "{refused}"
    );
    assert!(
        !refused.to_string().contains("partner.example"),
        "{refused}"
    );
    // The redirect is still there.
    assert_eq!(
        content
            .redirect_at("/partner")
            .await
            .unwrap()
            .unwrap()
            .location,
        "https://partner.example/offer"
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn an_editor_cannot_take_the_old_path_of_other_content(db: PgPool) {
    let content = content(&db).await;
    content.save(node("A", "/a"), None).await.unwrap();
    move_to(&content, "/a", "/b").await;
    let (editor, rules) = account_for(&db, &[]).await;
    assert!(
        content
            .save_as(node("New", "/a"), &editor, &rules, "")
            .await
            .is_err()
    );
    assert!(content.redirect_at("/a").await.unwrap().is_some());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn someone_who_manages_redirects_may_replace_one_with_content(db: PgPool) {
    let content = content(&db).await;
    content
        .add_redirect("/partner", "https://partner.example/offer", 301, None, true)
        .await
        .unwrap();
    let (manager, rules) = account_for(&db, &["administer redirects"]).await;
    content
        .save_as(node("Partner", "/partner"), &manager, &rules, "")
        .await
        .unwrap();
    assert_eq!(content.redirect_at("/partner").await.unwrap(), None);
    assert!(content.load_by_alias("/partner").await.unwrap().is_some());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn deleting_content_removes_its_redirects(db: PgPool) {
    let content = content(&db).await;
    let id = content.save(node("A", "/a"), None).await.unwrap();
    move_to(&content, "/a", "/b").await;
    let saved = content.load(id).await.unwrap().unwrap();
    content.delete(&saved).await.unwrap();
    assert_eq!(content.redirect_at("/a").await.unwrap(), None);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn redirects_by_hand_follow_the_content_when_its_path_changes(db: PgPool) {
    let content = content(&db).await;
    content.save(node("A", "/a"), None).await.unwrap();
    content
        .add_redirect("/old", "/a", 301, None, false)
        .await
        .unwrap();
    move_to(&content, "/a", "/b").await;
    assert_eq!(
        content.redirect_at("/old").await.unwrap().unwrap().location,
        "/b"
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_redirect_cannot_hide_a_page_of_the_site_or_content(db: PgPool) {
    let content = content(&db).await;
    content.save(node("A", "/a"), None).await.unwrap();
    for source in ["/weather", "/admin/anything", "/a", "/api/v1/x"] {
        let result = content
            .add_redirect(source, "/elsewhere", 301, None, false)
            .await;
        assert!(result.is_err(), "{source}");
    }
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn loops_and_chains_are_refused(db: PgPool) {
    let content = content(&db).await;
    assert!(
        content
            .add_redirect("/x", "/x/", 301, None, false)
            .await
            .is_err()
    );
    content
        .add_redirect("/x", "/y", 301, None, false)
        .await
        .unwrap();
    // Leads to a path that is redirected.
    assert!(
        content
            .add_redirect("/z", "/x", 301, None, false)
            .await
            .is_err()
    );
    // Is where another redirect leads.
    assert!(
        content
            .add_redirect("/y", "/w", 301, None, false)
            .await
            .is_err()
    );
    // Already has a redirect.
    assert!(
        content
            .add_redirect("/x", "/w", 301, None, false)
            .await
            .is_err()
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn other_sites_need_permission_and_https(db: PgPool) {
    let content = content(&db).await;
    let denied = content
        .add_redirect("/a", "https://example.com/", 301, None, false)
        .await;
    assert!(matches!(denied, Err(rustpal_entity::Error::Denied)));
    for target in [
        "http://example.com/",
        "//example.com",
        "javascript:alert(1)",
    ] {
        assert!(
            content
                .add_redirect("/a", target, 301, None, true)
                .await
                .is_err(),
            "{target}"
        );
    }
    content
        .add_redirect("/a", "https://example.com/x", 302, None, true)
        .await
        .unwrap();
    let found = content.redirect_at("/a").await.unwrap().unwrap();
    assert_eq!(
        (found.location.as_str(), found.status),
        ("https://example.com/x", 302)
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn redirects_are_listed_with_paging(db: PgPool) {
    let content = content(&db).await;
    for index in 0..3 {
        content
            .add_redirect(&format!("/o{index}"), "/t", 301, None, false)
            .await
            .unwrap();
    }
    let (page, total) = content.redirects(2, 0).await.unwrap();
    assert_eq!((page.len(), total), (2, 3));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_waiting_draft_keeps_the_redirect_until_its_path_goes_live(db: PgPool) {
    use rustpal_entity::{State, Transition, Workflow, WorkflowState};
    let state = |id: &str, published: bool| WorkflowState {
        id: id.into(),
        label: id.into(),
        published,
        live: published,
    };
    let transition = |id: &str, from: &[&str], to: &str| Transition {
        id: id.into(),
        label: id.into(),
        from: from.iter().map(|id| (*id).to_owned()).collect(),
        to: to.into(),
    };
    let content = content(&db).await;
    content
        .create_workflow(&Workflow {
            id: "review".into(),
            label: "Review".into(),
            initial: "draft".into(),
            states: vec![
                state("draft", false),
                state("review", false),
                state("published", true),
            ],
            transitions: vec![
                transition("edit", &["draft", "review", "published"], "draft"),
                transition("check", &["draft"], "review"),
                transition("approve", &["review"], "published"),
            ],
        })
        .await
        .unwrap();
    let original = content.content_type("article").await.unwrap();
    let mut moderated = original.clone();
    moderated.workflow = Some("review".into());
    content.update_type(&original, &moderated).await.unwrap();

    let mut first = node("Page", "/a");
    first.state = State::new("draft");
    let id = content.save(first, None).await.unwrap();
    for to in ["review", "published"] {
        let mut next = content
            .latest(content.load(id).await.unwrap().unwrap())
            .await
            .unwrap();
        next.state = State::new(to);
        content.save(next, None).await.unwrap();
    }
    content
        .add_redirect("/partner", "https://partner.example/offer", 301, None, true)
        .await
        .unwrap();

    let (manager, rules) = account_for(&db, &["administer redirects", "bypass node access"]).await;
    let mut draft = content
        .latest(content.load(id).await.unwrap().unwrap())
        .await
        .unwrap();
    draft.state = State::new("draft");
    draft.alias = Some("/partner".into());
    content.save_as(draft, &manager, &rules, "").await.unwrap();
    // The page still lives at /a, so /partner keeps going where it went.
    assert!(content.redirect_at("/partner").await.unwrap().is_some());
    assert!(content.load_by_alias("/partner").await.unwrap().is_none());

    for to in ["review", "published"] {
        let mut next = content
            .latest(content.load(id).await.unwrap().unwrap())
            .await
            .unwrap();
        next.state = State::new(to);
        content.save_as(next, &manager, &rules, "").await.unwrap();
    }
    assert_eq!(content.redirect_at("/partner").await.unwrap(), None);
    assert!(content.load_by_alias("/partner").await.unwrap().is_some());
}
