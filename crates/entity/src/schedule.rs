//! Changes of state that happen later, for a version that was approved.

use rustpal_auth::{Account, AccountPermissions, Roles, User, UserId};
use rustpal_core::EntityId;
use sqlx::Row;

use crate::{Content, Error, Node, Operation, Result, State, Workflow, content::Scheduled};

/// How far ahead a change can be scheduled, in seconds.
const MAX_AHEAD: i64 = 2 * 365 * 24 * 60 * 60;
/// Finished schedules are kept this many days, so the content page can show them.
pub const KEEP_DAYS: i64 = 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScheduleState {
    Waiting,
    Done,
    Failed,
}

impl ScheduleState {
    fn parse(text: &str) -> Self {
        match text {
            "done" => Self::Done,
            "failed" => Self::Failed,
            _ => Self::Waiting,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Done => "done",
            Self::Failed => "failed",
        }
    }
}

/// A change of state that is planned for a version of a node.
#[derive(Debug, Clone, PartialEq)]
pub struct Schedule {
    pub id: i64,
    /// The version that was approved.
    pub revision: i64,
    /// The ID of a transition of the workflow, or `published` or `draft`.
    pub transition: String,
    /// What people see for the transition.
    pub label: String,
    /// Unix time.
    pub run_at: i64,
    pub by: Option<String>,
    pub state: ScheduleState,
    pub outcome: Option<String>,
}

/// What happened to one schedule that was due.
#[derive(Debug, Clone, PartialEq)]
pub struct ScheduleRun {
    pub id: i64,
    pub node: i64,
    pub transition: String,
    /// Name of whoever scheduled it, if the account still exists.
    pub by: Option<String>,
    pub result: std::result::Result<(), String>,
}

/// The change that a schedule makes: the label and the state it leads to.
fn target(workflow: Option<&Workflow>, transition: &str) -> Option<(String, State)> {
    match workflow {
        Some(workflow) => workflow
            .transitions
            .iter()
            .find(|candidate| candidate.id == transition)
            .map(|found| (found.label.clone(), State::new(found.to.clone()))),
        None => match transition {
            "published" => Some(("Publish".to_owned(), State::published())),
            "draft" => Some(("Unpublish".to_owned(), State::draft())),
            _ => None,
        },
    }
}

/// Whether the database is away, rather than refusing this one change.
fn is_transient(error: &sqlx::Error) -> bool {
    match error {
        sqlx::Error::Io(_)
        | sqlx::Error::PoolTimedOut
        | sqlx::Error::PoolClosed
        | sqlx::Error::WorkerCrashed => true,
        // A deadlock or a serialization failure goes away when tried again.
        sqlx::Error::Database(found) => {
            matches!(found.code().as_deref(), Some("40P01" | "40001"))
        }
        _ => false,
    }
}

fn message(error: &Error) -> String {
    match error {
        Error::Database(_) => "The database could not make this change.".to_owned(),
        Error::Core(_) => "A module refused this change.".to_owned(),
        Error::Denied => "The person who scheduled this may not make this change any more.".into(),
        Error::Conflict => "The content was changed while this ran.".into(),
        other => other.to_string(),
    }
}

impl Content {
    /// Plans a change of state for a version of the node. Whoever schedules
    /// it needs the right to edit the node and the permission to use the
    /// transition from the state of that version.
    pub async fn schedule(
        &self,
        node: &Node,
        revision_id: i64,
        transition: &str,
        run_at: i64,
        account: &Account,
        permissions: &AccountPermissions,
    ) -> Result<i64> {
        let Some(EntityId(id)) = node.id else {
            return Err(Error::NotFound);
        };
        if !node
            .access(Operation::Update, account, permissions)
            .is_allowed()
        {
            return Err(Error::Denied);
        }
        let now = sqlx::query_scalar!(r#"SELECT extract(epoch FROM now())::bigint AS "now!""#)
            .fetch_one(&self.db)
            .await?;
        if run_at <= now {
            return Err(Error::invalid("runAt", "Choose a time in the future."));
        }
        if run_at > now + MAX_AHEAD {
            return Err(Error::invalid(
                "runAt",
                "Choose a time less than two years ahead.",
            ));
        }
        let revision = self
            .revision(node, revision_id)
            .await?
            .ok_or(Error::NotFound)?;
        let content_type = self.content_type(&node.content_type).await?;
        let workflow = self.workflow_of(&content_type).await?;
        if !revision
            .node
            .access_in(Operation::View, account, permissions, workflow.as_ref())
            .is_allowed()
        {
            return Err(Error::Denied);
        }
        if target(workflow.as_ref(), transition).is_none() {
            return Err(Error::invalid("transition", "Choose a change."));
        }
        if let Some(workflow) = &workflow {
            let usable = workflow
                .usable(std::slice::from_ref(&revision.node.state), permissions)
                .any(|found| found.id == transition);
            if !usable {
                return Err(Error::invalid(
                    "transition",
                    "You cannot make this change from the state of this version.",
                ));
            }
        }
        Ok(sqlx::query_scalar!(
            "INSERT INTO scheduled_transition (entity_id, revision_id, transition, run_at, scheduled_by)
            VALUES ($1, $2, $3, to_timestamp($4::bigint), $5) RETURNING id",
            id,
            revision_id,
            transition,
            run_at,
            account.id().map(|user| user.0)
        )
        .fetch_one(&self.db)
        .await?)
    }

    /// Cancels a change that still waits.
    pub async fn unschedule(
        &self,
        node: &Node,
        schedule: i64,
        account: &Account,
        permissions: &AccountPermissions,
    ) -> Result<()> {
        let Some(EntityId(id)) = node.id else {
            return Err(Error::NotFound);
        };
        if !node
            .access(Operation::Update, account, permissions)
            .is_allowed()
        {
            return Err(Error::Denied);
        }
        let removed = sqlx::query!(
            "DELETE FROM scheduled_transition WHERE id = $1 AND entity_id = $2 AND state = 'waiting'",
            schedule,
            id
        )
        .execute(&self.db)
        .await?;
        if removed.rows_affected() == 0 {
            return Err(Error::NotFound);
        }
        Ok(())
    }

    /// The schedules of a node, the ones that wait first.
    pub async fn schedules(&self, node: &Node) -> Result<Vec<Schedule>> {
        let Some(EntityId(id)) = node.id else {
            return Ok(vec![]);
        };
        let rows = sqlx::query!(
            r#"SELECT scheduled_transition.id, revision_id, transition, state, outcome,
                users.name AS "by?",
                extract(epoch FROM run_at)::bigint AS "run_at!"
            FROM scheduled_transition LEFT JOIN users ON users.id = scheduled_by
            WHERE entity_id = $1
            ORDER BY state <> 'waiting', run_at DESC LIMIT 50"#,
            id
        )
        .fetch_all(&self.db)
        .await?;
        let content_type = self.content_type(&node.content_type).await?;
        let workflow = self.workflow_of(&content_type).await?;
        Ok(rows
            .into_iter()
            .map(|row| Schedule {
                id: row.id,
                revision: row.revision_id,
                label: target(workflow.as_ref(), &row.transition)
                    .map_or_else(|| row.transition.clone(), |(label, _)| label),
                transition: row.transition,
                run_at: row.run_at,
                by: row.by,
                state: ScheduleState::parse(&row.state),
                outcome: row.outcome,
            })
            .collect())
    }

    /// The IDs of nodes that have a change waiting.
    pub async fn scheduled_ids(&self) -> Result<Vec<i64>> {
        Ok(sqlx::query_scalar!(
            "SELECT DISTINCT entity_id FROM scheduled_transition WHERE state = 'waiting'"
        )
        .fetch_all(&self.db)
        .await?)
    }

    /// When the next waiting change of each of these nodes is due, in seconds
    /// since 1970. Nodes with nothing scheduled are left out.
    pub async fn next_schedules(&self, ids: &[i64]) -> Result<Vec<(i64, i64)>> {
        let rows = sqlx::query!(
            r#"SELECT entity_id, EXTRACT(EPOCH FROM min(run_at))::bigint AS "at!"
            FROM scheduled_transition
            WHERE state = 'waiting' AND entity_id = ANY($1)
            GROUP BY entity_id"#,
            ids
        )
        .fetch_all(&self.db)
        .await?;
        Ok(rows
            .into_iter()
            .map(|row| (row.entity_id, row.at))
            .collect())
    }

    /// Runs the changes that are due, at most `limit`. A change that cannot
    /// be made is marked failed with its reason, and the next one goes on.
    /// The change and its mark as done are saved together, so that a crash
    /// never makes one run twice and servers that run this together never
    /// both make the same change.
    pub async fn run_due_schedules(&self, limit: i64) -> Result<Vec<ScheduleRun>> {
        let mut runs = Vec::new();
        for _ in 0..limit {
            let Some(row) = sqlx::query(
                "SELECT id, entity_id, revision_id, transition, scheduled_by FROM scheduled_transition
                WHERE state = 'waiting' AND run_at <= now()
                ORDER BY run_at, id LIMIT 1",
            )
            .fetch_optional(&self.db)
            .await?
            else {
                break;
            };
            let id: i64 = row.try_get("id")?;
            let node: i64 = row.try_get("entity_id")?;
            let revision: i64 = row.try_get("revision_id")?;
            let transition: String = row.try_get("transition")?;
            let by: Option<i64> = row.try_get("scheduled_by")?;
            let by_name = match by {
                Some(user) => {
                    sqlx::query_scalar!("SELECT name FROM users WHERE id = $1", user)
                        .fetch_optional(&self.db)
                        .await?
                }
                None => None,
            };
            let result = match self
                .perform(id, node, revision, &transition, by.map(UserId))
                .await
            {
                Ok(()) => Ok(()),
                // The database being away is not the schedule's fault: stop
                // and try again at the next run.
                Err(Error::Database(error)) if is_transient(&error) => {
                    return Err(Error::Database(error));
                }
                Err(error) => Err(message(&error)),
            };
            if let Err(reason) = &result {
                let marked = sqlx::query!(
                    "UPDATE scheduled_transition
                    SET state = 'failed', outcome = $2, finished_at = now()
                    WHERE id = $1 AND state = 'waiting'",
                    id,
                    reason
                )
                .execute(&self.db)
                .await?;
                // Another server got there first.
                if marked.rows_affected() == 0 {
                    continue;
                }
            }
            runs.push(ScheduleRun {
                id,
                node,
                transition,
                by: by_name,
                result,
            });
        }
        Ok(runs)
    }

    /// Forgets finished schedules after a while.
    pub async fn clean_schedules(&self) -> Result<()> {
        sqlx::query!(
            "DELETE FROM scheduled_transition
            WHERE state <> 'waiting' AND finished_at < now() - $1 * interval '1 day'",
            KEEP_DAYS as f64
        )
        .execute(&self.db)
        .await?;
        Ok(())
    }

    /// Makes one change. What the person who scheduled it may do is decided
    /// now, not when they scheduled it.
    async fn perform(
        &self,
        schedule: i64,
        node: i64,
        revision: i64,
        transition: &str,
        by: Option<UserId>,
    ) -> Result<()> {
        let account = match by {
            Some(user) => User::active_account(&self.db, user)
                .await
                .map_err(|_| Error::Denied)?,
            None => None,
        };
        let Some(account) = account else {
            return Err(Error::invalid(
                "by",
                "The person who scheduled this no longer has an active account.",
            ));
        };
        let permissions = {
            let mut connection = self.db.acquire().await?;
            Roles::load(&mut connection)
                .await
                .map_err(|_| Error::Denied)?
                .permissions_for(&account)
        };
        let live = self.load(EntityId(node)).await?.ok_or(Error::NotFound)?;
        if !live
            .access(Operation::Update, &account, &permissions)
            .is_allowed()
        {
            return Err(Error::Denied);
        }
        let pinned = self
            .revision(&live, revision)
            .await?
            .ok_or_else(|| Error::invalid("revision", "The scheduled version no longer exists."))?;
        let content_type = self.content_type(&live.content_type).await?;
        let workflow = self.workflow_of(&content_type).await?;
        let Some((label, state)) = target(workflow.as_ref(), transition) else {
            return Err(Error::invalid(
                "transition",
                "This change is not in the workflow any more.",
            ));
        };
        // Whether the change makes the content visible. A state can be live,
        // so that it replaces the live version, without being published.
        let publishes = match &workflow {
            Some(workflow) => workflow
                .state(state.as_str())
                .is_some_and(|found| found.published),
            None => state == State::published(),
        };
        let goes_live = match &workflow {
            Some(workflow) => workflow
                .state(state.as_str())
                .is_some_and(|found| found.live),
            None => true,
        };
        let stored = sqlx::query!(
            "SELECT current_revision, latest_revision FROM entity WHERE id = $1",
            node
        )
        .fetch_one(&self.db)
        .await?;
        // A version that came after the approved one is what is live now.
        // Putting the approved one back would lose that work, so a change that
        // publishes does not run. A takedown does: it is for the page that is
        // live when the time comes, whichever version that is.
        if stored.current_revision > Some(revision) {
            // Only a state that is live and not published takes the page
            // offline. One that is neither, such as a new draft, would copy the
            // live page over a newer draft, so it is refused like a publish.
            if publishes || !goes_live {
                return Err(Error::invalid(
                    "revision",
                    if live.is_published() {
                        "A newer version was published, so this schedule did not run."
                    } else {
                        "The content was changed after this version was approved. Schedule it again."
                    },
                ));
            }
            let from = self.live_states(&live).await?;
            if let Some(workflow) = &workflow {
                let usable = workflow
                    .usable(&from, &permissions)
                    .any(|found| found.id == transition);
                if !usable {
                    return Err(Error::invalid(
                        "transition",
                        "This change is not possible from the state the page is in now.",
                    ));
                }
            }
            // A newer draft keeps waiting beside a takedown that stays live.
            let on_live = workflow.is_some()
                && stored.latest_revision != stored.current_revision
                && goes_live;
            let expected = if workflow.is_some() && !on_live {
                stored.latest_revision
            } else {
                stored.current_revision
            };
            let mut next = Node {
                revision: expected,
                state,
                ..live
            };
            self.fit(&content_type, &mut next.fields).await?;
            self.store_from(
                next,
                by,
                &format!("{label} (scheduled)"),
                on_live,
                Some(&permissions),
                Some(Scheduled {
                    id: schedule,
                    start: workflow.is_some().then_some(from.as_slice()),
                }),
            )
            .await?;
            return Ok(());
        }
        if let Some(workflow) = &workflow {
            let usable = workflow
                .usable(std::slice::from_ref(&pinned.node.state), &permissions)
                .any(|found| found.id == transition);
            if !usable {
                return Err(Error::Denied);
            }
        }
        // A newer draft keeps waiting when the approved version goes live
        // beside it. Otherwise the new version comes after the latest one.
        let newer_draft = workflow.is_some() && stored.latest_revision != Some(revision);
        // Without a live version there is nothing to wait beside: putting the
        // approved version in would bury the newer one.
        if newer_draft && goes_live && !live.is_published() {
            return Err(Error::invalid(
                "revision",
                "The content was changed after this version was approved. Schedule it again.",
            ));
        }
        let on_live = newer_draft && goes_live;
        let expected = if workflow.is_some() && !on_live {
            stored.latest_revision
        } else {
            stored.current_revision
        };
        let mut next = Node {
            revision: expected,
            title: pinned.node.title.clone(),
            state,
            alias: pinned.node.alias.clone(),
            fields: pinned.node.fields.clone(),
            ..live
        };
        self.fit(&content_type, &mut next.fields).await?;
        self.check_new_references(&content_type, &next, &account, &permissions, None)
            .await?;
        let start = [pinned.node.state.clone()];
        self.store_from(
            next,
            by,
            &format!("{label} (scheduled)"),
            on_live,
            Some(&permissions),
            Some(Scheduled {
                id: schedule,
                start: workflow.is_some().then_some(start.as_slice()),
            }),
        )
        .await?;
        Ok(())
    }
}
