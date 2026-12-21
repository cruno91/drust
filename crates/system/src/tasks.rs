use std::{sync::Arc, time::Duration};

use async_trait::async_trait;
use sqlx::PgPool;

use crate::{Result, error::describe};

/// Work that repeats. Only one server runs it per interval.
#[async_trait]
pub trait ScheduledTask: Send + Sync {
    fn name(&self) -> &str;
    fn every(&self) -> Duration;
    async fn run(&self) -> Result<()>;
}

/// A task as the status page shows it.
#[derive(Debug, Clone)]
pub struct TaskStatus {
    pub name: String,
    /// UTC, as "2025-01-31 12:00:00".
    pub last_run_at: Option<String>,
    pub last_error: Option<String>,
}

/// Runs the tasks that are due. Returns how many ran on this server.
pub async fn run_due(db: &PgPool, tasks: &[Arc<dyn ScheduledTask>]) -> Result<usize> {
    let mut ran = 0;
    for task in tasks {
        sqlx::query!(
            "INSERT INTO scheduled_tasks (name) VALUES ($1) ON CONFLICT DO NOTHING",
            task.name()
        )
        .execute(db)
        .await?;
        // One statement decides who runs it, so two servers never both do.
        let claimed = sqlx::query_scalar!(
            "UPDATE scheduled_tasks SET last_run_at = now()
            WHERE name = $1 AND (last_run_at IS NULL OR last_run_at < now() - $2 * interval '1 second')
            RETURNING name",
            task.name(),
            task.every().as_secs_f64()
        )
        .fetch_optional(db)
        .await?;
        if claimed.is_none() {
            continue;
        }
        ran += 1;
        let error = match task.run().await {
            Ok(()) => None,
            Err(error) => {
                tracing::warn!(task = task.name(), ?error, "scheduled task failed");
                Some(describe(&error))
            }
        };
        sqlx::query!(
            "UPDATE scheduled_tasks SET last_error = $2 WHERE name = $1",
            task.name(),
            error
        )
        .execute(db)
        .await?;
    }
    Ok(ran)
}

pub async fn statuses(db: &PgPool) -> Result<Vec<TaskStatus>> {
    Ok(sqlx::query_as!(
        TaskStatus,
        r#"SELECT name, to_char(last_run_at AT TIME ZONE 'UTC', 'YYYY-MM-DD HH24:MI:SS') AS last_run_at,
            last_error
        FROM scheduled_tasks ORDER BY name"#
    )
    .fetch_all(db)
    .await?)
}

/// Deletes rows with one fixed statement.
struct Cleanup {
    name: &'static str,
    every: Duration,
    pool: PgPool,
    sql: &'static str,
}

#[async_trait]
impl ScheduledTask for Cleanup {
    fn name(&self) -> &str {
        self.name
    }
    fn every(&self) -> Duration {
        self.every
    }
    async fn run(&self) -> Result<()> {
        // The statements are constants in this file, never built from input.
        sqlx::query(self.sql).execute(&self.pool).await?;
        Ok(())
    }
}

/// The tasks every site has: they keep tables from growing forever.
pub fn built_in_tasks(db: &PgPool) -> Vec<Arc<dyn ScheduledTask>> {
    let hour = Duration::from_secs(60 * 60);
    let cleanup = |name, every, sql| -> Arc<dyn ScheduledTask> {
        Arc::new(Cleanup {
            name,
            every,
            pool: db.clone(),
            sql,
        })
    };
    vec![
        cleanup(
            "delete expired sessions",
            hour,
            "DELETE FROM sessions WHERE expires_at < now()",
        ),
        cleanup(
            "delete old login attempts",
            hour,
            "DELETE FROM login_attempts WHERE attempted_at < now() - interval '1 hour'",
        ),
        cleanup(
            "delete expired API tokens",
            hour * 24,
            "DELETE FROM api_token WHERE expires_at < now() - interval '30 days'",
        ),
        cleanup(
            "delete old log entries",
            hour / 6,
            // Besides age, a row limit keeps a flood from filling the disk.
            "DELETE FROM log_entries WHERE at < now() - interval '30 days'
            OR id <= (SELECT id FROM log_entries ORDER BY id DESC OFFSET 100000 LIMIT 1)",
        ),
    ]
}
