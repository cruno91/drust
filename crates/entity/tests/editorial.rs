#![allow(clippy::unwrap_used)]

use rustpal_auth::{
    Account, AccountPermissions, PermissionId, PermissionRegistry, Role, RoleId, Roles, User,
    UserId,
};
use rustpal_core::{EntityId, FieldValue};
use rustpal_entity::{
    Content, ContentType, DiffKind, Error, FieldDefinition, Node, PreviewKind, ScheduleState,
    State, Transition, Workflow, WorkflowState, compare, permissions, workflow_permissions,
};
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
        label: format!("Label of {id}"),
        from: from.iter().map(|id| (*id).to_owned()).collect(),
        to: to.into(),
    }
}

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

fn page() -> ContentType {
    ContentType {
        id: "page".into(),
        label: "Page".into(),
        workflow: Some("legal".into()),
        fields: vec![FieldDefinition {
            name: "body".into(),
            label: "Body".into(),
            field_type: "text".into(),
            multiple: true,
            ..Default::default()
        }],
    }
}

async fn site(db: &PgPool) -> Content {
    let content = Content::new(db.clone()).unwrap();
    content.create_workflow(&legal()).await.unwrap();
    content.create_type(&page()).await.unwrap();
    content
}

const ALL: [&str; 7] = [
    "access content",
    "edit any page content",
    "view all revisions",
    "view any unpublished content",
    "use legal transition create_draft",
    "use legal transition check",
    "use legal transition approve",
];

/// A user whose role is stored, so that it can be looked up again later.
async fn person(
    db: &PgPool,
    name: &str,
    granted: &[&'static str],
) -> (UserId, RoleId, Account, AccountPermissions) {
    let role = RoleId::new(format!("role_{name}")).unwrap();
    let mut defined = PermissionRegistry::default();
    for permission in permissions(&[page()], &[])
        .into_iter()
        .chain(workflow_permissions(&[legal()]))
    {
        defined.register(permission).unwrap();
    }
    Roles::update(db, |roles| {
        roles.add(Role::new(role.clone(), name))?;
        for permission in granted {
            roles.grant(&role, &PermissionId::new(permission), &defined)?;
        }
        Ok(())
    })
    .await
    .unwrap();
    let user = User::create(db, name, "correct horse", std::slice::from_ref(&role))
        .await
        .unwrap();
    let account = Account::user(user, [role.clone()]);
    let mut connection = db.acquire().await.unwrap();
    let permissions = Roles::load(&mut connection)
        .await
        .unwrap()
        .permissions_for(&account);
    (user, role, account, permissions)
}

async fn save(content: &Content, id: Option<EntityId>, title: &str, state: &str) -> EntityId {
    let mut node = match id {
        Some(id) => {
            let live = content.load(id).await.unwrap().unwrap();
            content.latest(live).await.unwrap()
        }
        None => Node::new("page", None),
    };
    node.title = title.into();
    node.state = State::new(state);
    content.save(node, None).await.unwrap()
}

async fn due(db: &PgPool) {
    sqlx::query("UPDATE scheduled_transition SET run_at = now() - interval '1 minute'")
        .execute(db)
        .await
        .unwrap();
}

fn tomorrow() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
        + 86_400
}

/// A node whose newest version waits in review, and the revision that holds it.
async fn in_review(content: &Content) -> (EntityId, Node, i64) {
    let id = save(content, None, "Terms", "draft").await;
    save(content, Some(id), "Terms", "legal_review").await;
    let node = content.load(id).await.unwrap().unwrap();
    let revision = content
        .latest(node.clone())
        .await
        .unwrap()
        .revision
        .unwrap();
    (id, node, revision)
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_due_schedule_publishes_the_approved_version_once(db: PgPool) {
    let content = site(&db).await;
    let (_, _, account, perms) = person(&db, "ada", &ALL).await;
    let (id, node, revision) = in_review(&content).await;
    content
        .schedule(&node, revision, "approve", tomorrow(), &account, &perms)
        .await
        .unwrap();
    assert_eq!(content.run_due_schedules(50).await.unwrap().len(), 0);
    due(&db).await;
    // Two servers at once still run it once.
    let (first, second) =
        tokio::join!(content.run_due_schedules(50), content.run_due_schedules(50));
    let runs = [first.unwrap(), second.unwrap()].concat();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].result, Ok(()));
    let live = content.load(id).await.unwrap().unwrap();
    assert!(live.is_published());
    let history = content.history(&live).await.unwrap();
    assert_eq!(history[0].note, "Label of approve (scheduled)");
    let schedules = content.schedules(&live).await.unwrap();
    assert_eq!(schedules[0].state, ScheduleState::Done);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_future_schedule_does_not_run(db: PgPool) {
    let content = site(&db).await;
    let (_, _, account, perms) = person(&db, "ada", &ALL).await;
    let (id, node, revision) = in_review(&content).await;
    content
        .schedule(&node, revision, "approve", tomorrow(), &account, &perms)
        .await
        .unwrap();
    assert!(content.run_due_schedules(50).await.unwrap().is_empty());
    assert!(!content.load(id).await.unwrap().unwrap().is_published());
    assert_eq!(content.scheduled_ids().await.unwrap(), [id.0]);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn the_approved_version_goes_live_and_a_newer_draft_keeps_waiting(db: PgPool) {
    let content = site(&db).await;
    let (_, _, account, perms) = person(&db, "ada", &ALL).await;
    let (id, _, _) = in_review(&content).await;
    save(&content, Some(id), "Terms", "published").await;
    save(&content, Some(id), "Terms 2", "draft").await;
    save(&content, Some(id), "Terms 2", "legal_review").await;
    let node = content.load(id).await.unwrap().unwrap();
    let revision = content
        .latest(node.clone())
        .await
        .unwrap()
        .revision
        .unwrap();
    content
        .schedule(&node, revision, "approve", tomorrow(), &account, &perms)
        .await
        .unwrap();
    // Someone edits on, after the approval.
    save(&content, Some(id), "Terms 3", "draft").await;
    due(&db).await;
    let runs = content.run_due_schedules(50).await.unwrap();
    assert_eq!(runs[0].result, Ok(()));
    let live = content.load(id).await.unwrap().unwrap();
    assert_eq!(live.title, "Terms 2");
    assert!(live.is_published());
    assert_eq!(live.draft.clone().unwrap().state, State::new("draft"));
    let draft = content.latest(live).await.unwrap();
    assert_eq!(draft.title, "Terms 3");
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn newer_changes_to_content_that_was_never_live_stop_the_schedule(db: PgPool) {
    let content = site(&db).await;
    let (_, _, account, perms) = person(&db, "ada", &ALL).await;
    let (id, node, revision) = in_review(&content).await;
    content
        .schedule(&node, revision, "approve", tomorrow(), &account, &perms)
        .await
        .unwrap();
    save(&content, Some(id), "Terms, newer", "draft").await;
    due(&db).await;
    let runs = content.run_due_schedules(50).await.unwrap();
    assert!(runs[0].result.is_err());
    let live = content.load(id).await.unwrap().unwrap();
    assert!(!live.is_published());
    assert_eq!(live.title, "Terms, newer");
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_revoked_permission_stops_the_schedule_and_says_why(db: PgPool) {
    let content = site(&db).await;
    let (_, role, account, perms) = person(&db, "ada", &ALL).await;
    let (id, node, revision) = in_review(&content).await;
    content
        .schedule(&node, revision, "approve", tomorrow(), &account, &perms)
        .await
        .unwrap();
    Roles::update(&db, |roles| {
        roles.revoke(&role, &PermissionId::new("use legal transition approve"))?;
        Ok(())
    })
    .await
    .unwrap();
    due(&db).await;
    let runs = content.run_due_schedules(50).await.unwrap();
    assert!(runs[0].result.is_err());
    assert!(!content.load(id).await.unwrap().unwrap().is_published());
    let schedules = content.schedules(&node).await.unwrap();
    assert_eq!(schedules[0].state, ScheduleState::Failed);
    assert!(schedules[0].outcome.is_some());
    // It does not run again.
    assert!(content.run_due_schedules(50).await.unwrap().is_empty());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_deleted_account_stops_the_schedule(db: PgPool) {
    let content = site(&db).await;
    let (user, _, account, perms) = person(&db, "ada", &ALL).await;
    let (_, node, revision) = in_review(&content).await;
    content
        .schedule(&node, revision, "approve", tomorrow(), &account, &perms)
        .await
        .unwrap();
    sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(user.0)
        .execute(&db)
        .await
        .unwrap();
    due(&db).await;
    let runs = content.run_due_schedules(50).await.unwrap();
    assert!(runs[0].result.is_err());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_transition_removed_from_the_workflow_fails_without_a_crash(db: PgPool) {
    let content = site(&db).await;
    let (_, _, account, perms) = person(&db, "ada", &ALL).await;
    let (id, node, revision) = in_review(&content).await;
    content
        .schedule(&node, revision, "approve", tomorrow(), &account, &perms)
        .await
        .unwrap();
    let mut changed = legal();
    changed.transitions.retain(|found| found.id != "approve");
    changed
        .transitions
        .push(transition("publish_now", &["legal_review"], "published"));
    content.update_workflow(&legal(), &changed).await.unwrap();
    due(&db).await;
    let runs = content.run_due_schedules(50).await.unwrap();
    assert!(runs[0].result.is_err());
    assert!(!content.load(id).await.unwrap().unwrap().is_published());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn scheduling_needs_the_transition_permission(db: PgPool) {
    let content = site(&db).await;
    let granted = &ALL[..6];
    let (_, _, account, perms) = person(&db, "ada", granted).await;
    let (_, node, revision) = in_review(&content).await;
    let result = content
        .schedule(&node, revision, "approve", tomorrow(), &account, &perms)
        .await;
    assert!(matches!(result, Err(Error::Invalid(errors)) if errors.contains_key("transition")));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn scheduling_needs_the_right_to_edit(db: PgPool) {
    let content = site(&db).await;
    let (_, _, account, perms) = person(&db, "ada", &["access content"]).await;
    let (_, node, revision) = in_review(&content).await;
    let result = content
        .schedule(&node, revision, "approve", tomorrow(), &account, &perms)
        .await;
    assert!(matches!(result, Err(Error::Denied)));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_time_in_the_past_or_a_revision_of_other_content_is_refused(db: PgPool) {
    let content = site(&db).await;
    let (_, _, account, perms) = person(&db, "ada", &ALL).await;
    let (_, node, revision) = in_review(&content).await;
    let past = content
        .schedule(&node, revision, "approve", 1_000, &account, &perms)
        .await;
    assert!(matches!(past, Err(Error::Invalid(errors)) if errors.contains_key("runAt")));
    let other = save(&content, None, "Other", "draft").await;
    let other = content.load(other).await.unwrap().unwrap();
    let foreign = content
        .schedule(&other, revision, "check", tomorrow(), &account, &perms)
        .await;
    assert!(matches!(foreign, Err(Error::NotFound)));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_schedule_can_be_cancelled_and_goes_with_the_node(db: PgPool) {
    let content = site(&db).await;
    let (_, _, account, perms) = person(&db, "ada", &ALL).await;
    let (_, node, revision) = in_review(&content).await;
    let first = content
        .schedule(&node, revision, "approve", tomorrow(), &account, &perms)
        .await
        .unwrap();
    content
        .unschedule(&node, first, &account, &perms)
        .await
        .unwrap();
    assert!(content.schedules(&node).await.unwrap().is_empty());
    content
        .schedule(&node, revision, "approve", tomorrow(), &account, &perms)
        .await
        .unwrap();
    content.delete(&node).await.unwrap();
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM scheduled_transition")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(left, 0);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn at_most_the_limit_runs_at_once(db: PgPool) {
    let content = site(&db).await;
    let (_, _, account, perms) = person(&db, "ada", &ALL).await;
    let (_, node, revision) = in_review(&content).await;
    for _ in 0..3 {
        content
            .schedule(&node, revision, "approve", tomorrow(), &account, &perms)
            .await
            .unwrap();
    }
    due(&db).await;
    assert_eq!(content.run_due_schedules(2).await.unwrap().len(), 2);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_preview_token_shows_the_latest_draft_of_its_node_only(db: PgPool) {
    let content = site(&db).await;
    let (_, _, account, perms) = person(&db, "ada", &ALL).await;
    let (id, node, _) = in_review(&content).await;
    save(&content, Some(id), "Terms, newest", "draft").await;
    let token = content
        .create_preview_link(&node, 24, PreviewKind::Share, &account, &perms)
        .await
        .unwrap();
    let shown = content.preview(&token).await.unwrap().unwrap();
    assert_eq!(shown.title, "Terms, newest");
    assert_eq!(shown.id, Some(id));
    let stored: Vec<u8> = sqlx::query_scalar("SELECT token_hash FROM preview_link")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_ne!(stored, token.as_bytes());
    assert_eq!(content.preview_links(&node).await.unwrap().len(), 1);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn expired_revoked_and_unknown_tokens_all_give_nothing(db: PgPool) {
    let content = site(&db).await;
    let (_, _, account, perms) = person(&db, "ada", &ALL).await;
    let (_, node, _) = in_review(&content).await;
    let expired = content
        .create_preview_link(&node, 24, PreviewKind::Share, &account, &perms)
        .await
        .unwrap();
    sqlx::query("UPDATE preview_link SET expires_at = now() - interval '1 minute'")
        .execute(&db)
        .await
        .unwrap();
    let revoked = content
        .create_preview_link(&node, 24, PreviewKind::Share, &account, &perms)
        .await
        .unwrap();
    let link = content.preview_links(&node).await.unwrap()[0].id;
    content
        .revoke_preview_link(&node, link, &account, &perms)
        .await
        .unwrap();
    for token in [expired.as_str(), revoked.as_str(), "nothing"] {
        assert!(content.preview(token).await.unwrap().is_none());
    }
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn only_someone_who_can_edit_makes_a_preview_link(db: PgPool) {
    let content = site(&db).await;
    let (_, _, account, perms) = person(&db, "ada", &["access content"]).await;
    let (_, node, _) = in_review(&content).await;
    let result = content
        .create_preview_link(&node, 24, PreviewKind::Share, &account, &perms)
        .await;
    assert!(matches!(result, Err(Error::Denied)));
    let (_, _, editor, editing) = person(&db, "bob", &ALL).await;
    let long = content
        .create_preview_link(&node, 24 * 31, PreviewKind::Share, &editor, &editing)
        .await;
    assert!(matches!(long, Err(Error::Invalid(_))));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn compare_marks_what_changed_between_versions(db: PgPool) {
    let content = site(&db).await;
    let mut node = Node::new("page", None);
    node.title = "Terms".into();
    node.fields.insert(
        "body".into(),
        vec![
            FieldValue::Text("one".into()),
            FieldValue::Text("two".into()),
        ],
    );
    let id = content.save(node, None).await.unwrap();
    let live = content.load(id).await.unwrap().unwrap();
    let mut next = content.latest(live).await.unwrap();
    next.title = "Terms 2".into();
    next.fields.insert(
        "body".into(),
        vec![
            FieldValue::Text("one".into()),
            FieldValue::Text("three".into()),
        ],
    );
    content.save(next, None).await.unwrap();
    let live = content.load(id).await.unwrap().unwrap();
    let history = content.history(&live).await.unwrap();
    let content_type = content.content_type("page").await.unwrap();
    let diffs = compare(&content_type, &history[1].node, &history[0].node, &|_| {
        String::new()
    });
    let title = diffs.iter().find(|diff| diff.name == "title").unwrap();
    assert!(title.changed);
    let body = diffs.iter().find(|diff| diff.name == "body").unwrap();
    assert!(body.changed);
    assert!(
        body.lines
            .iter()
            .any(|line| line.kind == DiffKind::Removed && line.text == "two")
    );
    assert!(
        body.lines
            .iter()
            .any(|line| line.kind == DiffKind::Added && line.text == "three")
    );
    assert!(
        !diffs
            .iter()
            .find(|diff| diff.name == "alias")
            .unwrap()
            .changed
    );
}
