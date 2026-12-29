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
use rustpal_mail::{Destination, Mailer, Message};
use rustpal_system::{
    CheckResult, JobDescription, JobError, JobHandler, Severity, StatusCheck, describe, enqueue,
};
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
    /// Why the last try failed, kept when the text is removed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

/// Queues an email. Takes a connection so that the job is saved in the same
/// transaction as the change that needs the email, if there is one.
pub async fn send_later(db: &mut PgConnection, message: Message) -> rustpal_system::Result<i64> {
    let payload = Payload {
        to: message.to,
        subject: message.subject,
        text: message.text,
        error: None,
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
            let mut reason =
                "the text of this email was removed after it could not be sent".to_owned();
            if let Some(error) = payload.error {
                reason = format!("{reason}; the error was: {error}");
            }
            return Err(JobError::Failed(reason));
        }
        self.0
            .send(Message {
                to: payload.to,
                subject: payload.subject,
                text: payload.text,
            })
            .await
            .map_err(|error| JobError::Failed(describe(&error)))
    }

    fn redact(&self, payload: &serde_json::Value, error: &str) -> Option<serde_json::Value> {
        let mut payload: Payload = serde_json::from_value(payload.clone()).ok()?;
        payload.text.clear();
        payload.error = Some(error.to_owned());
        serde_json::to_value(payload).ok()
    }

    fn summarize(&self, payload: &serde_json::Value) -> Option<JobDescription> {
        let payload: Payload = serde_json::from_value(payload.clone()).ok()?;
        Some(JobDescription {
            label: "Email".to_owned(),
            details: vec![
                format!("To: {}", payload.to),
                format!("Subject: {}", payload.subject),
            ],
            // The text is gone, and the message has a one-time link in it.
            retryable: !payload.text.is_empty(),
        })
    }
}

/// Says where email goes.
struct MailCheck(Destination);

#[async_trait]
impl StatusCheck for MailCheck {
    async fn check(&self) -> Vec<CheckResult> {
        let (severity, message) = match &self.0 {
            Destination::Smtp(host) => (Severity::Fine, format!("Email is sent through {host}.")),
            Destination::Log => (
                Severity::Warning,
                "Email is only written to the log, so nobody receives it. Set SMTP_URL to send it."
                    .to_owned(),
            ),
            Destination::Memory => (Severity::Fine, "Email is kept in memory.".to_owned()),
        };
        vec![CheckResult::new("Email", severity, message)]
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

    fn status_checks(&self) -> Vec<Arc<dyn StatusCheck>> {
        vec![Arc::new(MailCheck(self.0.destination()))]
    }
}
