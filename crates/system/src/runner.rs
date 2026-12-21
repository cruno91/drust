use std::{sync::Arc, time::Duration};

use rustpal_core::PluginRegistry;
use sqlx::PgPool;
use tokio::sync::watch;

use crate::{
    Result,
    jobs::{self, JobHandler},
    tasks::{self, ScheduledTask},
};

const CHECK_EVERY: Duration = Duration::from_secs(2);
/// Shorter than the lock on a claimed job, so a job never runs twice at once.
const JOB_LIMIT: Duration = Duration::from_secs(4 * 60);

/// Runs background jobs and scheduled tasks.
pub struct System {
    db: PgPool,
    handlers: PluginRegistry<dyn JobHandler>,
    tasks: Vec<Arc<dyn ScheduledTask>>,
    job_limit: Duration,
}

impl System {
    /// Starts without tasks. Add those of the modules with `add_task`.
    pub fn new(db: PgPool) -> Self {
        Self {
            tasks: Vec::new(),
            handlers: PluginRegistry::default(),
            job_limit: JOB_LIMIT,
            db,
        }
    }

    pub fn register_job(&mut self, handler: Arc<dyn JobHandler>) -> Result<()> {
        Ok(self.handlers.register(handler)?)
    }

    pub fn add_task(&mut self, task: Arc<dyn ScheduledTask>) {
        self.tasks.push(task);
    }

    /// How long a job may run before it fails.
    #[must_use]
    pub fn with_job_limit(mut self, limit: Duration) -> Self {
        // Never longer than the lock, or another server could start the job too.
        self.job_limit = limit.min(JOB_LIMIT);
        self
    }

    /// Does everything that is due now. Returns how many jobs and tasks ran.
    pub async fn tick(&self) -> Result<usize> {
        self.tick_until(&watch::channel(false).1).await
    }

    async fn tick_until(&self, shutdown: &watch::Receiver<bool>) -> Result<usize> {
        let tasks = tasks::run_due(&self.db, &self.tasks).await?;
        let jobs = jobs::run_due(&self.db, &self.handlers, self.job_limit, shutdown).await?;
        Ok(tasks + jobs)
    }

    /// Checks for work every couple of seconds until `shutdown` changes. A
    /// failure is logged and never stops the loop.
    pub async fn run(self, mut shutdown: watch::Receiver<bool>) {
        loop {
            if let Err(error) = self.tick_until(&shutdown).await {
                tracing::error!(?error, "could not run background work");
            }
            tokio::select! {
                () = tokio::time::sleep(CHECK_EVERY) => {}
                _ = shutdown.changed() => return,
            }
        }
    }
}
