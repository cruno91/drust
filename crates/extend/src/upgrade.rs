//! What a module gives `drust upgrade`: SQL for its own tables, Rust code that
//! runs once, and what to do when it is installed.

use std::{future::Future, sync::Arc};

use async_trait::async_trait;
use serde::Serialize;
use sqlx::PgPool;

use crate::Modules;

/// A SQL file for the tables of a module. Once a site has run it, it must not
/// change: add another instead.
#[derive(Debug, Clone, Copy)]
pub struct Migration {
    /// Sorts in the order the files run, such as `0001_forecasts`.
    pub id: &'static str,
    /// Usually `include_str!("../migrations/0001_forecasts.sql")`. It may hold
    /// several statements, and runs in one transaction.
    pub sql: &'static str,
}

/// When an update runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    /// After the SQL of drust and of every module, before the setup is imported.
    AfterSchema,
    /// After the setup is imported, for changes that need what it brings.
    AfterConfig,
}

/// Rust code that runs once on each site that already has the module. Sites
/// that install the module later never run it.
#[derive(Clone)]
pub struct Update {
    /// Sorts in the order the updates of the module run, such as
    /// `0001_fill_summaries`.
    pub id: &'static str,
    pub description: &'static str,
    pub stage: Stage,
    pub run: Arc<dyn UpdateFn>,
}

impl Update {
    pub fn new(
        id: &'static str,
        description: &'static str,
        stage: Stage,
        run: impl UpdateFn + 'static,
    ) -> Self {
        Self {
            id,
            description,
            stage,
            run: Arc::new(run),
        }
    }
}

impl std::fmt::Debug for Update {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Update")
            .field("id", &self.id)
            .field("stage", &self.stage)
            .finish_non_exhaustive()
    }
}

/// What an update or an install works with.
#[derive(Clone)]
pub struct UpdateContext {
    pub db: PgPool,
    pub modules: Modules,
}

impl UpdateContext {
    /// Adds a background job, for work too large to wait for, such as
    /// indexing all content again. The site serves while it runs.
    pub async fn enqueue(&self, kind: &str, payload: &impl Serialize) -> Result<i64, UpdateError> {
        let mut db = self.db.acquire().await?;
        Ok(drust_system::enqueue(&mut db, kind, payload, None).await?)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum UpdateError {
    #[error("database query failed")]
    Database(#[from] sqlx::Error),
    #[error(transparent)]
    Entity(#[from] drust_entity::Error),
    #[error(transparent)]
    System(#[from] drust_system::Error),
    #[error("{0}")]
    Failed(String),
}

/// The code of an update. A plain `async fn(UpdateContext) -> Result<(),
/// UpdateError>` is one.
#[async_trait]
pub trait UpdateFn: Send + Sync {
    async fn run(&self, ctx: UpdateContext) -> Result<(), UpdateError>;
}

#[async_trait]
impl<F, Fut> UpdateFn for F
where
    F: Fn(UpdateContext) -> Fut + Send + Sync,
    Fut: Future<Output = Result<(), UpdateError>> + Send,
{
    async fn run(&self, ctx: UpdateContext) -> Result<(), UpdateError> {
        self(ctx).await
    }
}

/// Whether `id` can name a module's migration or update: lower case letters,
/// digits and underscores.
pub fn is_valid_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_lower_case_words() {
        assert!(is_valid_id("0001_forecasts"));
        assert!(!is_valid_id(""));
        assert!(!is_valid_id("0001-forecasts"));
        assert!(!is_valid_id("Forecasts"));
        assert!(!is_valid_id("../x"));
    }

    #[test]
    fn stages_sort_in_the_order_they_run() {
        assert!(Stage::AfterSchema < Stage::AfterConfig);
    }
}
