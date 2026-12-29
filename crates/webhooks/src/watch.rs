//! The parts that look at content events and at how webhooks are doing.

use std::{sync::Arc, time::Duration};

use async_trait::async_trait;
use rustpal_core::{ContentEvent, ContentSubscriber, Plugin, SubscriberError};
use rustpal_system::{CheckResult, ScheduledTask, Severity, StatusCheck};

use crate::{Key, Webhooks};

/// How many tries are kept for each webhook.
const KEEP: i64 = 100;
/// Tries in a row that must have failed for the status page to warn.
const WARN_AFTER: i64 = 5;

/// Sends content events to the webhooks that want them.
pub struct Subscriber(pub Webhooks);

impl Plugin for Subscriber {
    fn id(&self) -> &str {
        "webhooks"
    }
    fn label(&self) -> &str {
        "Webhooks"
    }
}

#[async_trait]
impl ContentSubscriber for Subscriber {
    fn wants(&self, _: &ContentEvent) -> bool {
        // Without a key nothing can be signed, so webhooks are off.
        self.0.is_on()
    }

    async fn handle(&self, event: &ContentEvent) -> Result<(), SubscriberError> {
        let failed =
            |error: &dyn std::error::Error| SubscriberError(rustpal_system::describe(error));
        let ids = sqlx::query_scalar!(
            "SELECT id FROM webhook
            WHERE active AND $1 = ANY(events)
                AND (content_types = '{}' OR $2 = ANY(content_types))
            ORDER BY id",
            event.kind.name(),
            event.content_type
        )
        .fetch_all(&self.0.db)
        .await
        .map_err(|error| failed(&error))?;
        // One transaction, so that a try again does not send twice.
        let mut tx = self.0.db.begin().await.map_err(|error| failed(&error))?;
        for id in ids {
            self.0
                .queue(&mut tx, id, Some(event))
                .await
                .map_err(|error| failed(&error))?;
        }
        tx.commit().await.map_err(|error| failed(&error))
    }
}

/// Keeps the table of tries from growing.
pub struct Prune(pub Webhooks);

#[async_trait]
impl ScheduledTask for Prune {
    fn name(&self) -> &str {
        "delete old webhook deliveries"
    }
    fn every(&self) -> Duration {
        Duration::from_secs(60 * 60)
    }
    async fn run(&self) -> rustpal_system::Result<()> {
        sqlx::query!(
            "DELETE FROM webhook_delivery WHERE id IN (
                SELECT id FROM (
                    SELECT id, row_number() OVER (
                        PARTITION BY webhook_id ORDER BY at DESC, id DESC
                    ) AS place FROM webhook_delivery
                ) AS ranked WHERE place > $1
            )",
            KEEP
        )
        .execute(&self.0.db)
        .await?;
        Ok(())
    }
}

/// Says whether webhooks can work, and which of them do not.
pub struct WebhookStatus(pub Webhooks);

impl WebhookStatus {
    pub fn handler(webhooks: &Webhooks) -> Arc<dyn StatusCheck> {
        Arc::new(Self(webhooks.clone()))
    }
}

#[async_trait]
impl StatusCheck for WebhookStatus {
    async fn check(&self) -> Vec<CheckResult> {
        const TITLE: &str = "Webhooks";
        let mut results = self.keys_and_failures(TITLE).await;
        if self.0.allow_private {
            results.push(CheckResult::new(
                "Webhooks and private addresses",
                Severity::Warning,
                "Webhooks may use http and addresses inside your network (WEBHOOKS_ALLOW_PRIVATE=1). Turn this off outside development.",
            ));
        }
        results
    }
}

impl WebhookStatus {
    async fn keys_and_failures(&self, title: &str) -> Vec<CheckResult> {
        match self.0.key {
            Key::Missing => {
                return vec![CheckResult::new(
                    title,
                    Severity::Problem,
                    "Webhooks are off, because SECRET_KEY is not set. Set it to 32 random bytes in base64, for example from `openssl rand -base64 32`.",
                )];
            }
            Key::Invalid => {
                return vec![CheckResult::new(
                    title,
                    Severity::Problem,
                    "Webhooks are off, because SECRET_KEY is not 32 random bytes in base64. Make one with `openssl rand -base64 32`.",
                )];
            }
            Key::Ready(_) => {}
        }
        let failing = sqlx::query_scalar!(
            r#"SELECT webhook.label AS "label!" FROM webhook
            WHERE active AND (
                SELECT count(*) FILTER (WHERE status IS NULL OR status NOT BETWEEN 200 AND 299)
                FROM (
                    SELECT status FROM webhook_delivery
                    WHERE webhook_id = webhook.id ORDER BY at DESC, id DESC LIMIT $1
                ) AS recent
            ) = $1
            ORDER BY webhook.id"#,
            WARN_AFTER
        )
        .fetch_all(&self.0.db)
        .await;
        match failing {
            Ok(labels) if labels.is_empty() => {
                vec![CheckResult::new(title, Severity::Fine, "Webhooks work.")]
            }
            Ok(labels) => vec![CheckResult::new(
                title,
                Severity::Warning,
                format!(
                    "The last {WARN_AFTER} requests failed for: {}.",
                    labels.join(", ")
                ),
            )],
            Err(error) => vec![CheckResult::new(
                title,
                Severity::Problem,
                format!(
                    "Webhooks could not be checked: {}",
                    rustpal_system::describe(&error)
                ),
            )],
        }
    }
}
