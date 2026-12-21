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

/// Runs background jobs and scheduled tasks.
pub struct System {
    db: PgPool,
    handlers: PluginRegistry<dyn JobHandler>,
    tasks: Vec<Box<dyn ScheduledTask>>,
}

impl System {
    /// Starts with the tasks every site has.
    pub fn new(db: PgPool) -> Self {
        Self {
            tasks: tasks::built_in(&db),
            handlers: PluginRegistry::default(),
            db,
        }
    }

    pub fn register_job(&mut self, handler: Arc<dyn JobHandler>) -> Result<()> {
        Ok(self.handlers.register(handler)?)
    }

    pub fn add_task(&mut self, task: Box<dyn ScheduledTask>) {
        self.tasks.push(task);
    }

    /// Does everything that is due now. Returns how many jobs and tasks ran.
    pub async fn tick(&self) -> Result<usize> {
        let tasks = tasks::run_due(&self.db, &self.tasks).await?;
        Ok(tasks + jobs::run_due(&self.db, &self.handlers).await?)
    }

    /// Checks for work every couple of seconds until `shutdown` changes. A
    /// failure is logged and never stops the loop.
    pub async fn run(self, mut shutdown: watch::Receiver<bool>) {
        loop {
            if let Err(error) = self.tick().await {
                tracing::error!(%error, "could not run background work");
            }
            tokio::select! {
                () = tokio::time::sleep(CHECK_EVERY) => {}
                _ = shutdown.changed() => return,
            }
        }
    }
}
