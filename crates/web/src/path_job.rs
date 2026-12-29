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
    /// Which run of the update this batch belongs to. Batches of an older run
    /// stop, and a batch that runs twice does not start a second chain.
    #[serde(default)]
    pub pass: Option<i64>,
}

fn state_name(content_type: &str) -> String {
    format!("paths_pass.{content_type}")
}

/// Queues the first batch of a new run, which replaces a run that is going on.
pub(crate) async fn start(
    db: &PgPool,
    content_type: &str,
    only_missing: bool,
) -> Result<(), sqlx::Error> {
    let mut tx = db.begin().await?;
    let pass = sqlx::query_scalar!(
        r#"INSERT INTO config (name, data)
        VALUES ($1, jsonb_build_object('pass', 1, 'after', 0))
        ON CONFLICT (name) DO UPDATE SET data = jsonb_build_object(
            'pass', (config.data->>'pass')::bigint + 1, 'after', 0)
        RETURNING (data->>'pass')::bigint AS "pass!""#,
        state_name(content_type)
    )
    .fetch_one(&mut *tx)
    .await?;
    let payload = Payload {
        content_type: content_type.to_owned(),
        only_missing,
        after: 0,
        pass: Some(pass),
    };
    enqueue(&mut tx, REGENERATE_PATHS, &payload, None)
        .await
        .map_err(|error| sqlx::Error::Protocol(describe(&error)))?;
    tx.commit().await
}

/// Whether the batch belongs to the current run.
async fn is_current(db: &PgPool, payload: &Payload) -> Result<bool, sqlx::Error> {
    let Some(pass) = payload.pass else {
        return Ok(true);
    };
    let current = sqlx::query_scalar!(
        r#"SELECT (data->>'pass')::bigint AS "pass!" FROM config WHERE name = $1"#,
        state_name(&payload.content_type)
    )
    .fetch_optional(db)
    .await?;
    Ok(current == Some(pass))
}

/// Queues the batch after `payload.after`, once. A batch that runs again after
/// a crash finds that its successor is already queued.
async fn queue_next(db: &PgPool, payload: &Payload, next: i64) -> Result<(), sqlx::Error> {
    let mut tx = db.begin().await?;
    if let Some(pass) = payload.pass {
        let queued = sqlx::query!(
            "UPDATE config SET data = jsonb_set(data, '{after}', to_jsonb($3::bigint))
            WHERE name = $1 AND (data->>'pass')::bigint = $2
            AND (data->>'after')::bigint < $3",
            state_name(&payload.content_type),
            pass,
            next
        )
        .execute(&mut *tx)
        .await?;
        if queued.rows_affected() == 0 {
            return Ok(());
        }
    }
    let following = Payload {
        content_type: payload.content_type.clone(),
        only_missing: payload.only_missing,
        after: next,
        pass: payload.pass,
    };
    enqueue(&mut tx, REGENERATE_PATHS, &following, None)
        .await
        .map_err(|error| sqlx::Error::Protocol(describe(&error)))?;
    tx.commit().await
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
        if !is_current(&self.db, &payload)
            .await
            .map_err(|error| fail(&error))?
        {
            return Ok(());
        }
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
            queue_next(&self.db, &payload, next)
                .await
                .map_err(|error| fail(&error))?;
        }
        Ok(())
    }
}
