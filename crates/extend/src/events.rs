//! Hands content events to the modules that want them.
//!
//! Saving content writes a `content.event` job in the same transaction. That
//! job only fans out: for each subscriber that wants the event it writes a
//! job of its own, so every subscriber is tried again on its own.

use std::sync::Arc;

use async_trait::async_trait;
use rustpal_core::{ContentEvent, ContentSubscriber, Plugin};
use rustpal_entity::CONTENT_EVENT_JOB;
use rustpal_system::{JobError, JobHandler, enqueue};
use sqlx::PgPool;

/// The kind of job that one subscriber gets.
pub fn subscriber_job(subscriber: &str) -> String {
    format!("{CONTENT_EVENT_JOB}:{subscriber}")
}

pub(crate) struct FanOut {
    pub db: PgPool,
    pub subscribers: Vec<Arc<dyn ContentSubscriber>>,
    pub kind: String,
}

impl Plugin for FanOut {
    fn id(&self) -> &str {
        &self.kind
    }
    fn label(&self) -> &str {
        "Tell modules about a change to content"
    }
}

#[async_trait]
impl JobHandler for FanOut {
    async fn run(&self, payload: serde_json::Value) -> Result<(), JobError> {
        let event: ContentEvent = serde_json::from_value(payload.clone())?;
        // One transaction: either every interested subscriber gets a job, or
        // this job is tried again.
        let mut tx = self
            .db
            .begin()
            .await
            .map_err(|error| JobError::Failed(error.to_string()))?;
        for subscriber in self.subscribers.iter().filter(|s| s.wants(&event)) {
            enqueue(&mut tx, &subscriber_job(subscriber.id()), &payload, None)
                .await
                .map_err(|error| JobError::Failed(error.to_string()))?;
        }
        tx.commit()
            .await
            .map_err(|error| JobError::Failed(error.to_string()))
    }
}

pub(crate) struct Deliver {
    pub subscriber: Arc<dyn ContentSubscriber>,
    pub kind: String,
}

impl Plugin for Deliver {
    fn id(&self) -> &str {
        &self.kind
    }
    fn label(&self) -> &str {
        self.subscriber.label()
    }
}

#[async_trait]
impl JobHandler for Deliver {
    async fn run(&self, payload: serde_json::Value) -> Result<(), JobError> {
        let event: ContentEvent = serde_json::from_value(payload)?;
        self.subscriber
            .handle(&event)
            .await
            .map_err(|error| JobError::Failed(error.to_string()))
    }
}
