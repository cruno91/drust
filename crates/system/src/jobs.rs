use std::{sync::Arc, time::Duration};

use async_trait::async_trait;
use rustpal_core::{Plugin, PluginRegistry};
use serde::Serialize;
use sqlx::{PgConnection, PgPool};

use tokio::sync::watch;

use crate::{Result, error::describe};

/// How long a claimed job is kept from other servers.
const LOCK_MINUTES: i32 = 5;
/// The wait after the first failure; it doubles with every attempt.
const BACKOFF_SECONDS: i32 = 30;

/// Why a job did not finish. The text is shown to administrators.
#[derive(Debug, thiserror::Error)]
pub enum JobError {
    #[error("{0}")]
    Failed(String),
    #[error("the job's data is not valid")]
    Payload(#[from] serde_json::Error),
    #[error("no handler is registered for {0:?}")]
    UnknownKind(String),
}

/// Does the work for one kind of job. Its `id` is the kind.
///
/// Handlers must be async all the way: a job that times out is only stopped at
/// its next `.await`. Use `spawn_blocking`, with a limit of your own, for work
/// that blocks.
#[async_trait]
pub trait JobHandler: Plugin {
    async fn run(&self, payload: serde_json::Value) -> Result<(), JobError>;

    /// What a job that failed for the last time keeps as its data. Return
    /// `None` to keep it all. A handler whose data holds a secret removes it
    /// here, because failed jobs stay in the database and are shown to
    /// administrators. `error` is why the last try failed.
    fn redact(&self, _payload: &serde_json::Value, _error: &str) -> Option<serde_json::Value> {
        None
    }

    /// What administrators see of a failed job. `None` shows the kind of job
    /// and nothing else. It must not repeat anything that `redact` removed.
    fn summarize(&self, _payload: &serde_json::Value) -> Option<JobDescription> {
        None
    }
}

/// How a failed job is shown on the status page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JobDescription {
    /// What the job is, in a few plain words, such as `Email`.
    pub label: String,
    /// Lines such as the recipient.
    pub details: Vec<String>,
    /// Whether trying again can work. A job whose data was removed cannot.
    pub retryable: bool,
}

/// A job that is waiting, running or failed, for the status page.
#[derive(Debug, Clone, Serialize)]
pub struct JobSummary {
    pub id: i64,
    pub kind: String,
    pub attempts: i32,
    pub last_error: Option<String>,
    /// For the handler to describe. It is not sent to the browser.
    #[serde(skip)]
    pub payload: serde_json::Value,
}

/// Counts for the status page.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct JobCounts {
    pub waiting: i64,
    pub failed: i64,
}

/// Adds a job. It runs on whichever server claims it first.
///
/// Takes a connection so that the job can be saved in the same transaction as
/// the change that needs it. `delay` postpones the first run.
pub async fn enqueue(
    db: &mut PgConnection,
    kind: &str,
    payload: &impl Serialize,
    delay: Option<Duration>,
) -> Result<i64> {
    let payload = serde_json::to_value(payload)?;
    let seconds = delay.map_or(0.0, |delay| delay.as_secs_f64());
    Ok(sqlx::query_scalar!(
        "INSERT INTO jobs (kind, payload, run_at) VALUES ($1, $2, now() + $3 * interval '1 second')
        RETURNING id",
        kind,
        payload,
        seconds
    )
    .fetch_one(db)
    .await?)
}

struct Claimed {
    id: i64,
    kind: String,
    payload: serde_json::Value,
    attempts: i32,
}

/// Takes the next due job. `SKIP LOCKED` makes servers that ask at the same
/// time get different jobs, and the lock expires in case a server dies.
async fn claim(db: &PgPool) -> Result<Option<Claimed>> {
    Ok(sqlx::query_as!(
        Claimed,
        "UPDATE jobs SET locked_until = now() + $1 * interval '1 minute', attempts = attempts + 1
        WHERE id = (
            SELECT id FROM jobs
            WHERE run_at <= now() AND attempts < max_attempts
                AND (locked_until IS NULL OR locked_until < now())
            ORDER BY run_at, id
            LIMIT 1
            FOR UPDATE SKIP LOCKED
        )
        RETURNING id, kind, payload, attempts",
        f64::from(LOCK_MINUTES)
    )
    .fetch_optional(db)
    .await?)
}

/// Records how a try went. Does nothing if the job was claimed again since,
/// which can happen if this try ran longer than the lock lasts.
async fn finish(
    db: &PgPool,
    id: i64,
    attempts: i32,
    result: Result<(), JobError>,
    redacted: Option<serde_json::Value>,
) -> Result<()> {
    match result {
        Ok(()) => {
            sqlx::query!(
                "DELETE FROM jobs WHERE id = $1 AND attempts = $2",
                id,
                attempts
            )
            .execute(db)
            .await?;
        }
        Err(error) => {
            tracing::warn!(job = id, ?error, "job failed");
            // `attempts` already counts this try, so the wait grows 60, 120, ...
            sqlx::query!(
                "UPDATE jobs SET last_error = $2, locked_until = NULL,
                    run_at = now() + $3 * interval '1 second' * power(2, attempts),
                    payload = CASE WHEN attempts >= max_attempts
                        THEN COALESCE($5, payload) ELSE payload END
                WHERE id = $1 AND attempts = $4",
                id,
                describe(&error),
                f64::from(BACKOFF_SECONDS),
                attempts,
                redacted
            )
            .execute(db)
            .await?;
        }
    }
    Ok(())
}

/// Runs jobs that are due, one after the other, until none are left or
/// `shutdown` changes. A job that takes longer than `limit` fails. Returns how
/// many ran.
pub async fn run_due(
    db: &PgPool,
    handlers: &PluginRegistry<dyn JobHandler>,
    limit: Duration,
    shutdown: &watch::Receiver<bool>,
) -> Result<usize> {
    redact_abandoned(db, handlers).await?;
    let mut ran = 0;
    while !*shutdown.borrow() {
        let Some(job) = claim(db).await? else { break };
        ran += 1;
        let mut handler_of_job = None;
        let payload = job.payload.clone();
        let result = match handlers.get(&job.kind) {
            None => Err(JobError::UnknownKind(job.kind)),
            Some(handler) => {
                handler_of_job = Some(handler.clone());
                let handler: Arc<dyn JobHandler> = handler.clone();
                // A separate task, so that a panic fails the job and nothing else.
                let task = tokio::spawn(async move { handler.run(job.payload).await });
                let abort = task.abort_handle();
                match tokio::time::timeout(limit, task).await {
                    Ok(finished) => finished.unwrap_or_else(|_| {
                        Err(JobError::Failed("the job stopped unexpectedly".into()))
                    }),
                    Err(_) => {
                        abort.abort();
                        Err(JobError::Failed("the job took too long".into()))
                    }
                }
            }
        };
        // A kind without a handler cannot say what to keep, so it keeps nothing.
        let redacted = match (&result, &handler_of_job) {
            (Err(error), Some(handler)) => handler.redact(&payload, &describe(error)),
            (Err(_), None) => Some(serde_json::json!({})),
            (Ok(()), _) => None,
        };
        finish(db, job.id, job.attempts, result, redacted).await?;
    }
    Ok(ran)
}

/// A server that stops during a job's last try never records its failure, so
/// the job would keep its data for good. Such jobs are failed here, with the
/// data their handler keeps for failures.
async fn redact_abandoned(db: &PgPool, handlers: &PluginRegistry<dyn JobHandler>) -> Result<()> {
    let abandoned = sqlx::query!(
        "SELECT id, kind, payload FROM jobs
        WHERE attempts >= max_attempts AND locked_until < now() LIMIT 100"
    )
    .fetch_all(db)
    .await?;
    for job in abandoned {
        let error = "the server stopped during the last try";
        let redacted = handlers
            .get(&job.kind)
            .and_then(|handler| handler.redact(&job.payload, error));
        sqlx::query!(
            "UPDATE jobs SET locked_until = NULL, payload = COALESCE($2, payload),
                last_error = 'the server stopped during the last try'
            WHERE id = $1 AND attempts >= max_attempts AND locked_until < now()",
            job.id,
            redacted
        )
        .execute(db)
        .await?;
    }
    Ok(())
}

pub async fn counts(db: &PgPool) -> Result<JobCounts> {
    let row = sqlx::query!(
        r#"SELECT
            count(*) FILTER (WHERE attempts < max_attempts) AS "waiting!",
            count(*) FILTER (WHERE attempts >= max_attempts AND (locked_until IS NULL OR locked_until < now())) AS "failed!"
        FROM jobs"#
    )
    .fetch_one(db)
    .await?;
    Ok(JobCounts {
        waiting: row.waiting,
        failed: row.failed,
    })
}

/// Jobs that used all their attempts, newest first.
pub async fn failed(db: &PgPool) -> Result<Vec<JobSummary>> {
    Ok(sqlx::query_as!(
        JobSummary,
        "SELECT id, kind, attempts, last_error, payload FROM jobs
        WHERE attempts >= max_attempts AND (locked_until IS NULL OR locked_until < now())
        ORDER BY id DESC LIMIT 100"
    )
    .fetch_all(db)
    .await?)
}

/// One failed job, however long ago it failed.
pub async fn failed_one(db: &PgPool, id: i64) -> Result<Option<JobSummary>> {
    Ok(sqlx::query_as!(
        JobSummary,
        "SELECT id, kind, attempts, last_error, payload FROM jobs
        WHERE id = $1 AND attempts >= max_attempts
            AND (locked_until IS NULL OR locked_until < now())",
        id
    )
    .fetch_optional(db)
    .await?)
}

/// Gives a failed job a fresh set of attempts. Returns whether there was one.
pub async fn retry(db: &PgPool, id: i64) -> Result<bool> {
    let done = sqlx::query!(
        "UPDATE jobs SET attempts = 0, run_at = now(), locked_until = NULL
        WHERE id = $1 AND attempts >= max_attempts
            AND (locked_until IS NULL OR locked_until < now())",
        id
    )
    .execute(db)
    .await?;
    Ok(done.rows_affected() > 0)
}

/// Deletes a failed job. Returns whether there was one.
pub async fn delete_failed(db: &PgPool, id: i64) -> Result<bool> {
    let done = sqlx::query!(
        "DELETE FROM jobs WHERE id = $1 AND attempts >= max_attempts
            AND (locked_until IS NULL OR locked_until < now())",
        id
    )
    .execute(db)
    .await?;
    Ok(done.rows_affected() > 0)
}
