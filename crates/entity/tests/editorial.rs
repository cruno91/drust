#![allow(clippy::unwrap_used)]

use async_trait::async_trait;
use rustpal_auth::{
    Account, AccountPermissions, PermissionId, PermissionRegistry, Role, RoleId, Roles, User,
    UserId,
};
use rustpal_core::{EntityId, EventListener, FieldValue};
use rustpal_entity::{
    Content, ContentType, DiffKind, Error, FieldDefinition, Node, NodePresave, PreviewKind,
    ScheduleState, State, Transition, Workflow, WorkflowState, compare, permissions,
    workflow_permissions,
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
            // Live, so that it replaces the page, but not shown to visitors.
            state("archived", false, true),
        ],
        transitions: vec![
            transition(
                "create_draft",
                &["draft", "legal_review", "published"],
                "draft",
            ),
            transition("check", &["draft"], "legal_review"),
            transition("approve", &["legal_review"], "published"),
            transition("archive", &["published"], "archived"),
        ],
    }
}

fn page() -> ContentType {
    ContentType {
        preview_url: None,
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
        ..Default::default()
    }
}

async fn site(db: &PgPool) -> Content {
    let content = Content::new(db.clone()).unwrap();
    content.create_workflow(&legal()).await.unwrap();
    content.create_type(&page()).await.unwrap();
    content.create_type(&note()).await.unwrap();
    content
}

/// Pages that are not moderated: every save is live.
fn note() -> ContentType {
    ContentType {
        preview_url: None,
        id: "note".into(),
        label: "Note".into(),
        workflow: None,
        fields: vec![],
        ..Default::default()
    }
}

/// Refuses to save a published page titled "Bad", the way a module can.
struct Refuse;

#[async_trait]
impl EventListener<NodePresave> for Refuse {
    async fn handle(&self, event: &mut NodePresave) -> rustpal_core::Result<()> {
        if event.0.title == "Bad" && event.0.state == State::new("published") {
            return Err(rustpal_core::Error::Listener("no".into()));
        }
        Ok(())
    }
}

const ALL: [&str; 9] = [
    "edit any note content",
    "access content",
    "edit any page content",
    "view all revisions",
    "view any unpublished content",
    "use legal transition create_draft",
    "use legal transition check",
    "use legal transition approve",
    "use legal transition archive",
];

/// A user whose role is stored, so that it can be looked up again later.
async fn person(
    db: &PgPool,
    name: &str,
    granted: &[&'static str],
) -> (UserId, RoleId, Account, AccountPermissions) {
    let role = RoleId::new(format!("role_{name}")).unwrap();
    let mut defined = PermissionRegistry::default();
    for permission in permissions(&[page(), note()], &[])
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

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn an_older_approval_never_replaces_a_newer_version_that_was_published(db: PgPool) {
    let content = site(&db).await;
    let (_, _, account, perms) = person(&db, "ada", &ALL).await;
    let (id, node, revision) = in_review(&content).await;
    content
        .schedule(&node, revision, "approve", tomorrow(), &account, &perms)
        .await
        .unwrap();
    // Before then, someone fixes a typo and publishes it by hand.
    save(&content, Some(id), "Terms, fixed", "draft").await;
    save(&content, Some(id), "Terms, fixed", "legal_review").await;
    save(&content, Some(id), "Terms, fixed", "published").await;
    due(&db).await;
    let runs = content.run_due_schedules(50).await.unwrap();
    assert_eq!(
        runs[0].result,
        Err("A newer version was published, so this schedule did not run.".to_owned())
    );
    let live = content.load(id).await.unwrap().unwrap();
    assert_eq!(live.title, "Terms, fixed");
    assert_eq!(
        content.schedules(&live).await.unwrap()[0].state,
        ScheduleState::Failed
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn without_a_workflow_a_save_after_scheduling_is_not_overwritten(db: PgPool) {
    let content = site(&db).await;
    let (_, _, account, perms) = person(&db, "ada", &ALL).await;
    let mut node = Node::new("note", None);
    node.title = "Monday".into();
    node.state = State::new("draft");
    let id = content.save(node, None).await.unwrap();
    let node = content.load(id).await.unwrap().unwrap();
    let revision = node.revision.unwrap();
    content
        .schedule(&node, revision, "published", tomorrow(), &account, &perms)
        .await
        .unwrap();
    // On Friday the writer fixes it.
    let mut fixed = content.load(id).await.unwrap().unwrap();
    fixed.title = "Monday, fixed".into();
    content.save(fixed, None).await.unwrap();
    due(&db).await;
    let runs = content.run_due_schedules(50).await.unwrap();
    assert!(runs[0].result.is_err());
    assert_eq!(
        content.load(id).await.unwrap().unwrap().title,
        "Monday, fixed"
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_schedule_that_a_module_refuses_does_not_block_the_ones_after_it(db: PgPool) {
    let mut content = site(&db).await;
    content.presave.listen(0, std::sync::Arc::new(Refuse));
    let (_, _, account, perms) = person(&db, "ada", &ALL).await;
    let bad = save(&content, None, "Bad", "draft").await;
    save(&content, Some(bad), "Bad", "legal_review").await;
    let bad = content.load(bad).await.unwrap().unwrap();
    let bad_revision = content.latest(bad.clone()).await.unwrap().revision.unwrap();
    let (good, good_node, good_revision) = in_review(&content).await;
    for (node, revision) in [(&bad, bad_revision), (&good_node, good_revision)] {
        content
            .schedule(node, revision, "approve", tomorrow(), &account, &perms)
            .await
            .unwrap();
    }
    due(&db).await;
    // The refused one is due first.
    sqlx::query(
        "UPDATE scheduled_transition SET run_at = now() - interval '1 hour' WHERE entity_id = $1",
    )
    .bind(bad.id.unwrap().0)
    .execute(&db)
    .await
    .unwrap();
    let first = content.run_due_schedules(50).await.unwrap();
    assert_eq!(first.len(), 2);
    assert_eq!(
        first[0].result,
        Err("A module refused this change.".to_owned())
    );
    assert_eq!(first[1].result, Ok(()));
    assert!(content.load(good).await.unwrap().unwrap().is_published());
    // Later runs have nothing left to try.
    for _ in 0..3 {
        assert!(content.run_due_schedules(50).await.unwrap().is_empty());
    }
    let left = content.schedules(&bad).await.unwrap();
    assert_eq!(left[0].state, ScheduleState::Failed);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_scheduled_publish_is_put_in_the_search_index_like_any_save(db: PgPool) {
    let content = site(&db).await;
    let (_, _, account, perms) = person(&db, "ada", &ALL).await;
    let (id, node, revision) = in_review(&content).await;
    let indexed = |db: PgPool| async move {
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM search_index WHERE entity_id = $1")
            .bind(id.0)
            .fetch_one(&db)
            .await
            .unwrap()
    };
    assert_eq!(indexed(db.clone()).await, 0);
    content
        .schedule(&node, revision, "approve", tomorrow(), &account, &perms)
        .await
        .unwrap();
    due(&db).await;
    assert_eq!(
        content.run_due_schedules(50).await.unwrap()[0].result,
        Ok(())
    );
    assert_eq!(indexed(db.clone()).await, 1);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_preview_link_stops_when_its_maker_can_no_longer_edit(db: PgPool) {
    let content = site(&db).await;
    let (user, role, account, perms) = person(&db, "ada", &ALL).await;
    let (_, node, _) = in_review(&content).await;
    let token = content
        .create_preview_link(&node, 24, PreviewKind::Share, &account, &perms)
        .await
        .unwrap();
    assert!(content.preview(&token).await.unwrap().is_some());
    Roles::update(&db, |roles| {
        roles.revoke(&role, &PermissionId::new("edit any page content"))?;
        Ok(())
    })
    .await
    .unwrap();
    assert!(content.preview(&token).await.unwrap().is_none());
    // Blocked accounts lose their links too.
    Roles::update(&db, |roles| {
        let mut defined = PermissionRegistry::default();
        for permission in permissions(&[page(), note()], &[]) {
            defined.register(permission).unwrap();
        }
        roles.grant(&role, &PermissionId::new("edit any page content"), &defined)?;
        Ok(())
    })
    .await
    .unwrap();
    assert!(content.preview(&token).await.unwrap().is_some());
    sqlx::query("UPDATE users SET active = false WHERE id = $1")
        .bind(user.0)
        .execute(&db)
        .await
        .unwrap();
    assert!(content.preview(&token).await.unwrap().is_none());
}

/// A published page, with its live revision.
async fn published(content: &Content, title: &str) -> (EntityId, Node, i64) {
    let id = save(content, None, title, "draft").await;
    save(content, Some(id), title, "legal_review").await;
    save(content, Some(id), title, "published").await;
    let node = content.load(id).await.unwrap().unwrap();
    let revision = node.revision.unwrap();
    (id, node, revision)
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_scheduled_takedown_happens_even_after_a_fix_was_published(db: PgPool) {
    let content = site(&db).await;
    let (_, _, account, perms) = person(&db, "ada", &ALL).await;
    let (id, node, revision) = published(&content, "Sale").await;
    content
        .schedule(&node, revision, "archive", tomorrow(), &account, &perms)
        .await
        .unwrap();
    // Before the end of the sale, an editor publishes a fix.
    save(&content, Some(id), "Sale, fixed", "draft").await;
    save(&content, Some(id), "Sale, fixed", "legal_review").await;
    save(&content, Some(id), "Sale, fixed", "published").await;
    due(&db).await;
    let runs = content.run_due_schedules(50).await.unwrap();
    assert_eq!(runs[0].result, Ok(()));
    let live = content.load(id).await.unwrap().unwrap();
    assert!(!live.is_published());
    assert_eq!(live.state, State::new("archived"));
    // It is the version that was live, not the old one that was approved.
    assert_eq!(live.title, "Sale, fixed");
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_takedown_that_the_scheduler_may_not_make_from_the_live_state_fails(db: PgPool) {
    let content = site(&db).await;
    let (_, role, account, perms) = person(&db, "ada", &ALL).await;
    let (id, node, revision) = published(&content, "Sale").await;
    content
        .schedule(&node, revision, "archive", tomorrow(), &account, &perms)
        .await
        .unwrap();
    save(&content, Some(id), "Sale, fixed", "draft").await;
    save(&content, Some(id), "Sale, fixed", "legal_review").await;
    save(&content, Some(id), "Sale, fixed", "published").await;
    Roles::update(&db, |roles| {
        roles.revoke(&role, &PermissionId::new("use legal transition archive"))?;
        Ok(())
    })
    .await
    .unwrap();
    due(&db).await;
    let runs = content.run_due_schedules(50).await.unwrap();
    assert!(runs[0].result.is_err());
    assert!(content.load(id).await.unwrap().unwrap().is_published());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn without_a_workflow_a_takedown_also_applies_to_what_is_live_now(db: PgPool) {
    let content = site(&db).await;
    let (_, _, account, perms) = person(&db, "ada", &ALL).await;
    let mut node = Node::new("note", None);
    node.title = "Offer".into();
    node.state = State::new("published");
    let id = content.save(node, None).await.unwrap();
    let node = content.load(id).await.unwrap().unwrap();
    let revision = node.revision.unwrap();
    content
        .schedule(&node, revision, "draft", tomorrow(), &account, &perms)
        .await
        .unwrap();
    let mut fixed = content.load(id).await.unwrap().unwrap();
    fixed.title = "Offer, fixed".into();
    content.save(fixed, None).await.unwrap();
    due(&db).await;
    assert_eq!(
        content.run_due_schedules(50).await.unwrap()[0].result,
        Ok(())
    );
    let live = content.load(id).await.unwrap().unwrap();
    assert!(!live.is_published());
    assert_eq!(live.title, "Offer, fixed");
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn the_reason_names_what_stopped_the_schedule(db: PgPool) {
    let content = site(&db).await;
    let (_, _, account, perms) = person(&db, "ada", &ALL).await;
    let changed = "The content was changed after this version was approved. Schedule it again.";
    // Never live: newer saves are not "published".
    let (id, node, revision) = in_review(&content).await;
    content
        .schedule(&node, revision, "approve", tomorrow(), &account, &perms)
        .await
        .unwrap();
    save(&content, Some(id), "Terms, newer", "draft").await;
    due(&db).await;
    let runs = content.run_due_schedules(50).await.unwrap();
    assert_eq!(runs[0].result, Err(changed.to_owned()));
    // A live page that was archived by hand after the approval.
    let (id, _, _) = published(&content, "Sale").await;
    save(&content, Some(id), "Sale 2", "draft").await;
    save(&content, Some(id), "Sale 2", "legal_review").await;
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
    let mut offline = content.load(id).await.unwrap().unwrap();
    offline.state = State::new("archived");
    content
        .save_live_as(offline, &account, &perms, "")
        .await
        .unwrap();
    due(&db).await;
    let runs = content.run_due_schedules(50).await.unwrap();
    assert_eq!(runs[0].result, Err(changed.to_owned()));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn deleting_the_node_while_its_schedule_runs_does_not_deadlock(db: PgPool) {
    let content = site(&db).await;
    let (_, _, account, perms) = person(&db, "ada", &ALL).await;
    let (id, node, revision) = in_review(&content).await;
    content
        .schedule(&node, revision, "approve", tomorrow(), &account, &perms)
        .await
        .unwrap();
    due(&db).await;
    // The deletion holds the entity row first, as deleting a node does.
    let mut deleting = db.begin().await.unwrap();
    sqlx::query("SELECT id FROM entity WHERE id = $1 FOR UPDATE")
        .bind(id.0)
        .fetch_one(&mut *deleting)
        .await
        .unwrap();
    let delete = async {
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        sqlx::query("DELETE FROM scheduled_transition WHERE entity_id = $1")
            .bind(id.0)
            .execute(&mut *deleting)
            .await
            .unwrap();
        deleting.commit().await.unwrap();
    };
    let (runs, ()) = tokio::join!(content.run_due_schedules(50), delete);
    // The run waited for the deletion, then found nothing left to do.
    assert!(runs.unwrap().iter().all(|run| run.result.is_err()));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_scheduled_publish_sends_a_published_event_and_a_failed_one_sends_none(db: PgPool) {
    let mut content = site(&db).await;
    content.presave.listen(0, std::sync::Arc::new(Refuse));
    let (_, _, account, perms) = person(&db, "ada", &ALL).await;
    let events = |db: PgPool| async move {
        let payloads = sqlx::query_scalar::<_, serde_json::Value>(
            "SELECT payload FROM jobs WHERE kind = $1 ORDER BY id",
        )
        .bind(rustpal_entity::CONTENT_EVENT_JOB)
        .fetch_all(&db)
        .await
        .unwrap();
        payloads
            .into_iter()
            .map(|payload| serde_json::from_value::<rustpal_core::ContentEvent>(payload).unwrap())
            .collect::<Vec<_>>()
    };
    let (id, node, revision) = in_review(&content).await;
    content
        .schedule(&node, revision, "approve", tomorrow(), &account, &perms)
        .await
        .unwrap();
    let bad = save(&content, None, "Bad", "draft").await;
    save(&content, Some(bad), "Bad", "legal_review").await;
    let bad = content.load(bad).await.unwrap().unwrap();
    let bad_revision = content.latest(bad.clone()).await.unwrap().revision.unwrap();
    content
        .schedule(&bad, bad_revision, "approve", tomorrow(), &account, &perms)
        .await
        .unwrap();
    let before = events(db.clone()).await.len();
    due(&db).await;
    let runs = content.run_due_schedules(50).await.unwrap();
    assert_eq!(runs.len(), 2);
    let sent = events(db.clone()).await;
    // One event, for the page that was published, and none for the refusal.
    assert_eq!(sent.len(), before + 1);
    let last = sent.last().unwrap();
    assert_eq!(last.kind, rustpal_core::ContentEventKind::Published);
    assert!(last.live);
    assert_eq!(last.entity, id);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_content_type_refuses_a_preview_address_that_is_not_safe(db: PgPool) {
    let content = site(&db).await;
    let mut kind = page();
    kind.id = "story".into();
    kind.preview_url = Some("javascript:alert(1)".into());
    assert!(matches!(
        content.create_type(&kind).await,
        Err(Error::Invalid(_))
    ));
    kind.preview_url = Some("https://site.example/preview/{token}".into());
    content.create_type(&kind).await.unwrap();
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_scheduled_new_draft_never_replaces_a_newer_draft_with_the_live_page(db: PgPool) {
    let content = site(&db).await;
    let (_, _, account, perms) = person(&db, "ada", &ALL).await;
    let (id, node, revision) = published(&content, "V1").await;
    content
        .schedule(
            &node,
            revision,
            "create_draft",
            tomorrow(),
            &account,
            &perms,
        )
        .await
        .unwrap();
    // V2 goes live, and then someone saves a draft.
    save(&content, Some(id), "V2", "draft").await;
    save(&content, Some(id), "V2", "legal_review").await;
    save(&content, Some(id), "V2", "published").await;
    save(&content, Some(id), "Newer draft", "draft").await;
    due(&db).await;
    let runs = content.run_due_schedules(50).await.unwrap();
    assert_eq!(
        runs[0].result,
        Err("A newer version was published, so this schedule did not run.".to_owned())
    );
    let live = content.load(id).await.unwrap().unwrap();
    assert_eq!(live.title, "V2");
    assert!(live.is_published());
    assert_eq!(content.latest(live).await.unwrap().title, "Newer draft");
}
