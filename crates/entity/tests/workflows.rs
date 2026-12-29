#![allow(clippy::unwrap_used)]

use rustpal_auth::{
    Account, AccountPermissions, PermissionId, PermissionRegistry, Role, RoleId, Roles, User,
    UserId,
};
use rustpal_core::EntityId;
use rustpal_entity::{
    Content, ContentType, Error, Node, State, Transition, Workflow, WorkflowState, permissions,
    workflow_permissions,
};
use serde_json::json;
use sqlx::PgPool;

fn state(id: &str, published: bool, live: bool) -> WorkflowState {
    WorkflowState {
        id: id.into(),
        label: id.into(),
        published,
        live,
    }
}

fn transition(id: &str, from: &[&str], to: &str) -> Transition {
    Transition {
        id: id.into(),
        label: id.into(),
        from: from.iter().map(|id| (*id).to_owned()).collect(),
        to: to.into(),
    }
}

/// Drafts go through a legal check before they can be published.
fn legal() -> Workflow {
    Workflow {
        id: "legal".into(),
        label: "Legal".into(),
        initial: "draft".into(),
        states: vec![
            state("draft", false, false),
            state("legal_review", false, false),
            state("published", true, true),
        ],
        transitions: vec![
            transition(
                "create_draft",
                &["draft", "legal_review", "published"],
                "draft",
            ),
            transition("check", &["draft"], "legal_review"),
            transition("approve", &["legal_review"], "published"),
        ],
    }
}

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
    content.create_workflow(&legal()).await.unwrap();
    content.create_type(&page(Some("legal"))).await.unwrap();
    content
}

async fn change(content: &Content, id: EntityId, title: &str, state: &str) -> Result<(), Error> {
    let live = content.load(id).await.unwrap().unwrap();
    let mut node = content.latest(live).await.unwrap();
    node.title = title.into();
    node.state = State::new(state);
    content.save(node, None).await.map(drop)
}

fn account_for(
    user: UserId,
    granted: &[&'static str],
    workflows: &[Workflow],
) -> (Account, AccountPermissions) {
    let mut defined = PermissionRegistry::default();
    for permission in permissions(&[page(Some("legal"))], &[])
        .into_iter()
        .chain(workflow_permissions(workflows))
    {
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
async fn a_custom_state_works_from_start_to_finish(db: PgPool) {
    let content = site(&db).await;
    let mut node = Node::new("page", None);
    node.title = "Terms".into();
    node.alias = Some("/terms".into());
    let id = content.save(node, None).await.unwrap();

    // Nothing leads from a draft straight to publishing.
    let result = change(&content, id, "Terms", "published").await;
    assert!(matches!(result, Err(Error::Invalid(errors)) if errors.contains_key("state")));
    change(&content, id, "Terms", "legal_review").await.unwrap();
    assert!(
        content
            .in_state(&State::new("legal_review"), 10)
            .await
            .unwrap()
            .len()
            == 1
    );
    assert!(
        content
            .load_by_alias("/terms")
            .await
            .unwrap()
            .is_some_and(|node| !node.is_published())
    );
    change(&content, id, "Terms", "published").await.unwrap();
    assert!(content.load(id).await.unwrap().unwrap().is_published());

    // The new draft waits beside the published page, and so does the check.
    change(&content, id, "Terms 2", "draft").await.unwrap();
    change(&content, id, "Terms 2", "legal_review")
        .await
        .unwrap();
    let live = content.load(id).await.unwrap().unwrap();
    assert_eq!((live.title.as_str(), live.is_published()), ("Terms", true));
    assert_eq!(live.draft.unwrap().state, State::new("legal_review"));
    change(&content, id, "Terms 2", "published").await.unwrap();
    let live = content.load(id).await.unwrap().unwrap();
    assert_eq!((live.title.as_str(), live.draft), ("Terms 2", None));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn states_the_workflow_does_not_have_are_refused(db: PgPool) {
    let content = site(&db).await;
    let mut node = Node::new("page", None);
    node.title = "Terms".into();
    node.state = State::new("archived");
    let result = content.save(node, None).await;
    assert!(matches!(result, Err(Error::Invalid(errors)) if errors.contains_key("state")));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_transition_is_refused_without_its_permission(db: PgPool) {
    let content = site(&db).await;
    let workflows = [legal()];
    let user = User::create(&db, "ada", "correct horse", &[])
        .await
        .unwrap();
    let mut node = Node::new("page", None);
    node.title = "Terms".into();
    let id = content.save(node, None).await.unwrap();
    let live = content.load(id).await.unwrap().unwrap();
    let mut checked = content.latest(live).await.unwrap();
    checked.state = State::new("legal_review");

    let (account, nobody) = account_for(user, &["access content"], &workflows);
    let result = content
        .save_as(checked.clone(), &account, &nobody, "")
        .await;
    assert!(matches!(result, Err(Error::Denied)));

    // Another transition does not do.
    let (account, drafter) = account_for(user, &["use legal transition create_draft"], &workflows);
    let result = content
        .save_as(checked.clone(), &account, &drafter, "")
        .await;
    assert!(matches!(result, Err(Error::Denied)));

    let (account, checker) = account_for(user, &["use legal transition check"], &workflows);
    content
        .save_as(checked, &account, &checker, "")
        .await
        .unwrap();

    // Whoever bypasses node access may use every transition that exists.
    let live = content.load(id).await.unwrap().unwrap();
    let mut approved = content.latest(live).await.unwrap();
    approved.state = State::new("published");
    let (account, boss) = account_for(user, &["bypass node access"], &workflows);
    content
        .save_as(approved, &account, &boss, "")
        .await
        .unwrap();
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_state_in_use_cannot_be_removed(db: PgPool) {
    let content = site(&db).await;
    let mut node = Node::new("page", None);
    node.title = "Terms".into();
    let id = content.save(node, None).await.unwrap();
    change(&content, id, "Terms", "legal_review").await.unwrap();

    let original = legal();
    let mut changed = original.clone();
    changed.states.retain(|state| state.id != "legal_review");
    changed.transitions = vec![
        transition("create_draft", &["draft", "published"], "draft"),
        transition("publish", &["draft"], "published"),
    ];
    let Err(Error::Invalid(errors)) = content.update_workflow(&original, &changed).await else {
        panic!("the state is in use");
    };
    assert!(errors["states"].contains("1 version uses"), "{errors:?}");

    change(&content, id, "Terms", "draft").await.unwrap();
    // The version in review is still in the history.
    assert!(content.update_workflow(&original, &changed).await.is_err());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_workflow_in_use_cannot_be_deleted(db: PgPool) {
    let content = site(&db).await;
    let result = content.delete_workflow("legal").await;
    assert!(matches!(result, Err(Error::Invalid(errors)) if errors["form"].contains("page")));
    content
        .update_type(&page(Some("legal")), &page(None))
        .await
        .unwrap();
    content.delete_workflow("legal").await.unwrap();
    assert!(content.workflow("legal").await.unwrap().is_none());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn workflows_are_checked(db: PgPool) {
    let content = Content::new(db).unwrap();
    let mut broken = legal();
    broken.initial = "nowhere".into();
    broken.states[2].live = false;
    broken.transitions[1].to = "gone".into();
    broken.transitions[2].from = vec![];
    broken.states.push(state("draft", false, false));
    let Err(Error::Invalid(errors)) = content.create_workflow(&broken).await else {
        panic!("this is broken");
    };
    for key in [
        "initial",
        "states.2.live",
        "transitions.1.to",
        "transitions.2.from",
        "states.3.id",
    ] {
        assert!(errors.contains_key(key), "{key}: {errors:?}");
    }
    let mut unpublished = legal();
    unpublished.states[2].published = false;
    let Err(Error::Invalid(errors)) = content.create_workflow(&unpublished).await else {
        panic!("nothing is published");
    };
    assert!(errors.contains_key("states"));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn content_types_need_a_workflow_that_exists(db: PgPool) {
    let content = Content::new(db).unwrap();
    let result = content.create_type(&page(Some("missing"))).await;
    assert!(matches!(result, Err(Error::Invalid(errors)) if errors.contains_key("workflow")));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn content_types_keep_the_states_their_content_is_in(db: PgPool) {
    let content = site(&db).await;
    let mut node = Node::new("page", None);
    node.title = "Terms".into();
    let id = content.save(node, None).await.unwrap();
    change(&content, id, "Terms", "legal_review").await.unwrap();
    let result = content.update_type(&page(Some("legal")), &page(None)).await;
    assert!(
        matches!(result, Err(Error::Invalid(errors)) if errors["workflow"].contains("legal_review"))
    );
    let result = content
        .update_type(&page(Some("legal")), &page(Some("editorial")))
        .await;
    assert!(
        matches!(result, Err(Error::Invalid(errors)) if errors["workflow"].contains("legal_review"))
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn what_a_state_means_cannot_change_while_versions_are_in_it(db: PgPool) {
    let content = site(&db).await;
    let mut node = Node::new("page", None);
    node.title = "Terms".into();
    let id = content.save(node, None).await.unwrap();
    change(&content, id, "Terms", "legal_review").await.unwrap();

    // Versions in the state would become visible, or hidden.
    let original = legal();
    for flags in [(true, true), (false, true)] {
        let mut changed = original.clone();
        (changed.states[1].published, changed.states[1].live) = flags;
        let Err(Error::Invalid(errors)) = content.update_workflow(&original, &changed).await else {
            panic!("the state is in use");
        };
        assert!(errors["states"].contains("1 version uses"), "{errors:?}");
    }
    assert!(!content.load(id).await.unwrap().unwrap().is_published());

    // A state that nothing is in can be changed freely.
    let mut changed = original.clone();
    changed.states.push(state("extra", false, false));
    content.update_workflow(&original, &changed).await.unwrap();
    let mut flipped = changed.clone();
    flipped.states[3].published = true;
    flipped.states[3].live = true;
    content.update_workflow(&changed, &flipped).await.unwrap();
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_draft_cannot_skip_review_through_a_transition_of_the_live_page(db: PgPool) {
    // `fix_typo` publishes small changes to a published page, but a draft has
    // to be reviewed before it is published.
    let strict = Workflow {
        id: "strict".into(),
        label: "Strict".into(),
        initial: "draft".into(),
        states: vec![
            state("draft", false, false),
            state("review", false, false),
            state("published", true, true),
        ],
        transitions: vec![
            transition("create_draft", &["draft", "review", "published"], "draft"),
            transition("submit", &["draft"], "review"),
            transition("publish", &["review"], "published"),
            transition("fix_typo", &["published"], "published"),
        ],
    };
    let content = Content::new(db.clone()).unwrap();
    content.create_workflow(&strict).await.unwrap();
    content.create_type(&page(Some("strict"))).await.unwrap();
    let user = User::create(&db, "eve", "correct horse", &[])
        .await
        .unwrap();
    let mut node = Node::new("page", None);
    node.title = "Terms".into();
    node.state = State::new("draft");
    let id = content.save(node, None).await.unwrap();
    change(&content, id, "Terms", "review").await.unwrap();
    change(&content, id, "Terms", "published").await.unwrap();

    let eve = [
        "access content",
        "use strict transition create_draft",
        "use strict transition submit",
        "use strict transition fix_typo",
        "edit any page content",
    ];
    let (account, perms) = account_for(user, &eve, std::slice::from_ref(&strict));
    let live = content.load(id).await.unwrap().unwrap();
    let mut draft = content.latest(live).await.unwrap();
    draft.title = "Unreviewed".into();
    draft.state = State::new("draft");
    content.save_as(draft, &account, &perms, "").await.unwrap();

    // The draft is a draft: it can be saved again, or sent for review, but
    // the live page's own transition does not apply to it.
    let live = content.load(id).await.unwrap().unwrap();
    let mut skipped = content.latest(live).await.unwrap();
    skipped.state = State::new("published");
    let result = content.save_as(skipped.clone(), &account, &perms, "").await;
    assert!(matches!(result, Err(Error::Denied)));
    // Not even with the permission to publish without a check.
    let result = content.save_with_note(skipped, None, "").await;
    assert!(matches!(result, Err(Error::Invalid(errors)) if errors.contains_key("state")));
    let live = content.load(id).await.unwrap().unwrap();
    assert_eq!(live.title, "Terms");
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn old_content_types_with_moderation_use_the_editorial_workflow(db: PgPool) {
    let old = json!({ "id": "news", "label": "News", "moderated": true, "fields": [] });
    let unmoderated = json!({ "id": "page", "label": "Page", "moderated": false, "fields": [] });
    let current = json!({ "id": "blog", "label": "Blog", "workflow": "legal", "fields": [] });
    let types: Vec<ContentType> = [old, unmoderated, current]
        .into_iter()
        .map(|item| serde_json::from_value(item).unwrap())
        .collect();
    let workflows: Vec<_> = types.iter().map(|kind| kind.workflow.as_deref()).collect();
    assert_eq!(workflows, [Some("editorial"), None, Some("legal")]);
    // The old setting is not written again.
    assert!(
        serde_json::to_value(&types[0])
            .unwrap()
            .get("moderated")
            .is_none()
    );

    // The one that came with the site exists, with the same states as before.
    let content = Content::new(db).unwrap();
    let editorial = content.workflow("editorial").await.unwrap().unwrap();
    let ids: Vec<_> = editorial
        .states
        .iter()
        .map(|state| state.id.as_str())
        .collect();
    assert_eq!(ids, ["draft", "review", "published", "archived"]);
    content.create_type(&types[0]).await.unwrap();
}
