//! Sending email as background jobs, so that a message that cannot be sent is
//! tried again, and administrators see it when it never arrives.
//!
//! Account emails hold one-time links. Tokens are stored only as hashes, but a
//! message waiting in the queue holds the whole link. So the job row is deleted
//! as soon as the message is sent, and when the last try fails the text is
//! blanked: a failed job keeps only the recipient, the subject and the error.

use std::sync::Arc;

use async_trait::async_trait;
use rustpal_core::Plugin;
use rustpal_mail::{Mailer, Message};
use rustpal_system::{JobError, JobHandler, enqueue};
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;

use crate::Module;

/// The kind of job that sends an email.
pub const SEND_EMAIL: &str = "send_email";

/// What a waiting job holds. `text` is empty once the job has failed for good.
#[derive(Debug, Serialize, Deserialize)]
struct Payload {
    to: String,
    subject: String,
    text: String,
}

/// Queues an email. Takes a connection so that the job is saved in the same
/// transaction as the change that needs the email, if there is one.
pub async fn send_later(db: &mut PgConnection, message: Message) -> rustpal_system::Result<i64> {
    let payload = Payload {
        to: message.to,
        subject: message.subject,
        text: message.text,
    };
    enqueue(db, SEND_EMAIL, &payload, None).await
}

/// Sends the emails that were queued with [`send_later`].
pub struct SendEmail(pub Mailer);

impl Plugin for SendEmail {
    fn id(&self) -> &str {
        SEND_EMAIL
    }
    fn label(&self) -> &str {
        "Send email"
    }
}

#[async_trait]
impl JobHandler for SendEmail {
    async fn run(&self, payload: serde_json::Value) -> Result<(), JobError> {
        let payload: Payload = serde_json::from_value(payload)?;
        if payload.text.is_empty() {
            return Err(JobError::Failed(
                "the text of this email was removed after it could not be sent".into(),
            ));
        }
        self.0
            .send(Message {
                to: payload.to,
                subject: payload.subject,
                text: payload.text,
            })
            .await
            .map_err(|error| JobError::Failed(error.to_string()))
    }

    fn redact(&self, payload: &serde_json::Value) -> Option<serde_json::Value> {
        let mut payload: Payload = serde_json::from_value(payload.clone()).ok()?;
        payload.text.clear();
        serde_json::to_value(payload).ok()
    }
}

/// The module that sends email. The site replaces it with `Mailer` it has set
/// up, because the mailer depends on settings that are only known later.
pub struct MailModule(pub Mailer);

impl Module for MailModule {
    fn id(&self) -> &str {
        "mail"
    }

    fn label(&self) -> &str {
        "Email"
    }

    fn job_handlers(&self) -> Vec<Arc<dyn JobHandler>> {
        vec![Arc::new(SendEmail(self.0.clone()))]
    }
}
