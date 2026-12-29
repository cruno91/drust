//! Sending one request.

use std::{
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use async_trait::async_trait;
use rustpal_core::{ContentEvent, Plugin};
use rustpal_system::{JobError, JobHandler, enqueue};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgConnection;

use crate::{Error, Webhooks, guard, sign, store::Result};

/// The kind of job that sends one request.
pub const DELIVER_JOB: &str = "webhook.deliver";

const TIMEOUT: Duration = Duration::from_secs(10);
/// Of the answer, only this much is read, and none of it is kept.
const READ_AT_MOST: usize = 1024;

/// What a delivery job holds. There is no secret in it: that is read from the
/// database when the request is made.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct DeliverJob {
    webhook: i64,
    /// The same for every try, so that receivers can tell repeats.
    message: String,
    at: String,
    /// `None` for a test.
    event: Option<ContentEvent>,
}

impl DeliverJob {
    /// What is sent. It has no field values: receivers ask the API, with
    /// their own access, so drafts never reach them.
    fn body(&self) -> Value {
        match &self.event {
            Some(event) => json!({
                "type": event.kind.name(),
                "id": event.uuid,
                "content_type": event.content_type,
                "revision": event.revision,
                "live": event.live,
                "url": format!("/api/v1/content/{}/{}", event.content_type, event.uuid),
                "at": event.at,
            }),
            None => json!({ "type": "webhook.test", "at": self.at }),
        }
    }
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| i64::try_from(time.as_secs()).unwrap_or(0))
}

/// The same for the same webhook and the same event, however often the event
/// is handled again (for example after a crash), so receivers can drop repeats.
/// A test has no event, so it gets a new one every time.
fn message_id(webhook: i64, event: Option<&ContentEvent>) -> String {
    use sha2::{Digest, Sha256};
    let Some(event) = event else {
        let [a, b]: [u64; 2] = rand::random();
        return format!("msg_{a:016x}{b:016x}");
    };
    let mut hash = Sha256::new();
    for part in [
        webhook.to_string(),
        event.kind.name().to_owned(),
        event.uuid.clone(),
        event.revision.map_or_else(String::new, |r| r.to_string()),
        event.at.clone(),
    ] {
        // A length first, so that parts cannot run into each other.
        hash.update(part.len().to_string().as_bytes());
        hash.update(b":");
        hash.update(part.as_bytes());
    }
    let digest = hash.finalize();
    let hex: String = digest.iter().take(16).map(|b| format!("{b:02x}")).collect();
    format!("msg_{hex}")
}

impl Webhooks {
    /// Queues the sending of an event, in the transaction `db` belongs to.
    pub(crate) async fn queue(
        &self,
        db: &mut PgConnection,
        webhook: i64,
        event: Option<&ContentEvent>,
    ) -> Result<()> {
        let job = DeliverJob {
            webhook,
            message: message_id(webhook, event),
            at: time::OffsetDateTime::now_utc()
                .format(&time::format_description::well_known::Rfc3339)
                .unwrap_or_default(),
            event: event.cloned(),
        };
        enqueue(db, DELIVER_JOB, &job, None).await?;
        Ok(())
    }

    /// Queues a request that only says that the webhook works.
    pub async fn send_test(&self, id: i64) -> Result<()> {
        if !self.is_on() {
            return Err(Error::Off);
        }
        self.get(id).await?;
        let mut db = self.db.acquire().await?;
        self.queue(&mut db, id, None).await
    }

    /// Makes the request. The text of an error is for administrators.
    async fn deliver(
        &self,
        job: &DeliverJob,
    ) -> std::result::Result<Option<i32>, (Option<i32>, String)> {
        let hook = match self.get(job.webhook).await {
            Ok(hook) => hook,
            // Deleted since the job was made.
            Err(Error::NotFound) => return Ok(None),
            Err(error) => return Err((None, error.to_string())),
        };
        if !hook.active && job.event.is_some() {
            return Ok(None);
        }
        let secret = match self.secret(job.webhook).await {
            Ok(secret) => secret,
            Err(error) => return Err(self.refuse(job, error.to_string()).await),
        };
        // Checked again for every try: the name may lead somewhere else now.
        let target = match guard::resolve(&hook.url, self.allow_private).await {
            Ok(target) => target,
            Err(error) => return Err(self.refuse(job, error.to_string()).await),
        };

        let body = job.body().to_string();
        let timestamp = now();
        let Some(signature) = sign::sign(&secret, &job.message, timestamp, body.as_bytes()) else {
            let text = "The secret could not be used to sign.".to_owned();
            return Err(self.refuse(job, text).await);
        };
        let mut client = reqwest::Client::builder()
            // A redirect could lead to an address that was not checked.
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .timeout(TIMEOUT)
            .user_agent("Rustpal-Webhooks");
        if let Some(name) = &target.name {
            client = client.resolve_to_addrs(name, &target.addrs);
        }
        let client = client
            .build()
            .map_err(|error| (None, error.without_url().to_string()))?;

        let started = Instant::now();
        let result = client
            .post(target.url)
            .header("content-type", "application/json")
            .header("webhook-id", &job.message)
            .header("webhook-timestamp", timestamp.to_string())
            .header("webhook-signature", signature)
            .body(body)
            .send()
            .await;
        let took = i32::try_from(started.elapsed().as_millis()).unwrap_or(i32::MAX);
        let mut response = match result {
            Ok(response) => response,
            Err(error) => {
                let text = if error.is_timeout() {
                    "The other website did not answer within 10 seconds.".to_owned()
                } else {
                    format!("The request failed: {}", error.without_url())
                };
                self.log(job, None, Some(&text), took).await;
                return Err((None, text));
            }
        };
        let status = i32::from(response.status().as_u16());
        let mut read = 0;
        while read < READ_AT_MOST {
            match response.chunk().await {
                Ok(Some(chunk)) => read += chunk.len(),
                _ => break,
            }
        }
        if response.status().is_success() {
            self.log(job, Some(status), None, took).await;
            return Ok(Some(status));
        }
        let text = if response.status().is_redirection() {
            format!("The other website answered {status}. Redirects are not followed.")
        } else {
            format!("The other website answered {status}.")
        };
        self.log(job, Some(status), Some(&text), took).await;
        Err((Some(status), text))
    }

    /// A try that failed before a request was made.
    async fn refuse(&self, job: &DeliverJob, text: String) -> (Option<i32>, String) {
        self.log(job, None, Some(&text), 0).await;
        (None, text)
    }

    async fn log(&self, job: &DeliverJob, status: Option<i32>, error: Option<&str>, took: i32) {
        if let Err(error) = self
            .record(job.webhook, &job.body(), status, error, took)
            .await
        {
            tracing::error!(?error, "could not record a webhook delivery");
        }
    }
}

/// The job that sends requests.
pub struct Deliver(pub Webhooks);

impl Plugin for Deliver {
    fn id(&self) -> &str {
        DELIVER_JOB
    }
    fn label(&self) -> &str {
        "Send a webhook"
    }
}

#[async_trait]
impl JobHandler for Deliver {
    async fn run(&self, payload: Value) -> Result<(), JobError> {
        let job: DeliverJob = serde_json::from_value(payload)?;
        match self.0.deliver(&job).await {
            Ok(_) => Ok(()),
            Err((_, text)) => Err(JobError::Failed(text)),
        }
    }
}

impl Deliver {
    pub fn handler(webhooks: &Webhooks) -> Arc<dyn JobHandler> {
        Arc::new(Self(webhooks.clone()))
    }
}
