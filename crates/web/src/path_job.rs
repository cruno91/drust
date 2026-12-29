//! Gives existing content the paths that its type's pattern makes, in the
//! background and in batches, so that a large site does not time out.

use std::sync::Arc;

use async_trait::async_trait;
use rustpal_core::Plugin;
use rustpal_entity::Content;
use rustpal_system::{JobError, JobHandler, describe, enqueue};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;

pub(crate) const REGENERATE_PATHS: &str = "regenerate_paths";

#[derive(Serialize, Deserialize)]
pub(crate) struct Payload {
    pub content_type: String,
    /// Leave the paths that content already has.
    pub only_missing: bool,
    /// The ID of the last node of the previous batch.
    #[serde(default)]
    pub after: i64,
}

pub(crate) struct RegeneratePaths {
    pub db: PgPool,
    pub content: Arc<Content>,
}

impl Plugin for RegeneratePaths {
    fn id(&self) -> &str {
        REGENERATE_PATHS
    }
    fn label(&self) -> &str {
        "Update paths of content"
    }
}

#[async_trait]
impl JobHandler for RegeneratePaths {
    async fn run(&self, payload: serde_json::Value) -> Result<(), JobError> {
        let payload: Payload = serde_json::from_value(payload)?;
        let fail = |error: &dyn std::error::Error| JobError::Failed(describe(error));
        let content_type = self
            .content
            .content_type(&payload.content_type)
            .await
            .map_err(|error| fail(&error))?;
        let done = self
            .content
            .regenerate_paths(&content_type, payload.only_missing, payload.after)
            .await
            .map_err(|error| fail(&error))?;
        if let Some(next) = done.next {
            let next = Payload {
                after: next,
                ..payload
            };
            let mut connection = self.db.acquire().await.map_err(|error| fail(&error))?;
            enqueue(&mut connection, REGENERATE_PATHS, &next, None)
                .await
                .map_err(|error| fail(&error))?;
        }
        Ok(())
    }
}
