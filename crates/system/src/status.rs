use std::sync::Arc;

use async_trait::async_trait;
use serde::Serialize;
use sqlx::PgPool;

use crate::{jobs, tasks};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Fine,
    Warning,
    Problem,
}

/// One line of the status page.
#[derive(Debug, Clone, Serialize)]
pub struct CheckResult {
    pub title: String,
    pub severity: Severity,
    pub message: String,
}

impl CheckResult {
    pub fn new(title: &str, severity: Severity, message: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            severity,
            message: message.into(),
        }
    }
}

/// Looks at one part of the site and says whether it works. Other crates add
/// their own.
#[async_trait]
pub trait StatusCheck: Send + Sync {
    async fn check(&self) -> Vec<CheckResult>;
}

/// The checks every site has: the database, the job queue and the scheduled
/// tasks.
pub fn built_in_checks(db: &PgPool) -> Vec<Arc<dyn StatusCheck>> {
    vec![
        Arc::new(Database(db.clone())),
        Arc::new(Jobs(db.clone())),
        Arc::new(Tasks(db.clone())),
    ]
}

/// The checks to run.
pub struct StatusChecks(Vec<Arc<dyn StatusCheck>>);

impl From<Vec<Arc<dyn StatusCheck>>> for StatusChecks {
    fn from(checks: Vec<Arc<dyn StatusCheck>>) -> Self {
        Self(checks)
    }
}

impl StatusChecks {
    #[must_use]
    pub fn with(mut self, check: Arc<dyn StatusCheck>) -> Self {
        self.0.push(check);
        self
    }

    pub async fn run(&self) -> Vec<CheckResult> {
        let mut results = Vec::new();
        for check in &self.0 {
            results.extend(check.check().await);
        }
        results
    }
}

struct Database(PgPool);

#[async_trait]
impl StatusCheck for Database {
    async fn check(&self) -> Vec<CheckResult> {
        let version = sqlx::query_scalar!(r#"SELECT version() AS "version!""#)
            .fetch_one(&self.0)
            .await;
        let migration = sqlx::query!(
            r#"SELECT version, description FROM _sqlx_migrations
            WHERE success ORDER BY version DESC LIMIT 1"#
        )
        .fetch_optional(&self.0)
        .await;
        let mut results = Vec::new();
        results.push(match version {
            // "PostgreSQL 18.1 on x86_64..." is more than people need.
            Ok(version) => CheckResult::new(
                "Database",
                Severity::Fine,
                format!(
                    "Connected. {}.",
                    version.split(" on ").next().unwrap_or(&version)
                ),
            ),
            Err(_) => CheckResult::new(
                "Database",
                Severity::Problem,
                "The site cannot reach its database.",
            ),
        });
        results.push(match migration {
            Ok(Some(row)) => CheckResult::new(
                "Database updates",
                Severity::Fine,
                format!("The latest update is {}: {}.", row.version, row.description),
            ),
            Ok(None) => CheckResult::new(
                "Database updates",
                Severity::Warning,
                "No database updates have been recorded.",
            ),
            Err(_) => CheckResult::new(
                "Database updates",
                Severity::Problem,
                "The database updates could not be read.",
            ),
        });
        results
    }
}

struct Jobs(PgPool);

#[async_trait]
impl StatusCheck for Jobs {
    async fn check(&self) -> Vec<CheckResult> {
        let result = match jobs::counts(&self.0).await {
            Ok(counts) if counts.failed > 0 => CheckResult::new(
                "Background jobs",
                Severity::Problem,
                format!(
                    "{} failed. {} waiting to run.",
                    counts.failed, counts.waiting
                ),
            ),
            Ok(counts) => CheckResult::new(
                "Background jobs",
                Severity::Fine,
                format!("{} waiting to run. None have failed.", counts.waiting),
            ),
            Err(_) => CheckResult::new(
                "Background jobs",
                Severity::Problem,
                "The jobs could not be counted.",
            ),
        };
        vec![result]
    }
}

struct Tasks(PgPool);

#[async_trait]
impl StatusCheck for Tasks {
    async fn check(&self) -> Vec<CheckResult> {
        let Ok(statuses) = tasks::statuses(&self.0).await else {
            return vec![CheckResult::new(
                "Scheduled tasks",
                Severity::Problem,
                "The tasks could not be read.",
            )];
        };
        if statuses.is_empty() {
            return vec![CheckResult::new(
                "Scheduled tasks",
                Severity::Warning,
                "No task has run yet. They start a few seconds after the site starts.",
            )];
        }
        statuses
            .into_iter()
            .map(|task| {
                let title = format!("Task: {}", task.name);
                match (task.last_error, task.last_run_at) {
                    (Some(error), _) => CheckResult::new(
                        &title,
                        Severity::Problem,
                        format!("The last run failed: {error}"),
                    ),
                    (None, Some(at)) => {
                        CheckResult::new(&title, Severity::Fine, format!("Last ran at {at} UTC."))
                    }
                    (None, None) => CheckResult::new(&title, Severity::Warning, "Has not run yet."),
                }
            })
            .collect()
    }
}
