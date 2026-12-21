//! Sending plain-text email.

use std::{
    env,
    sync::{Arc, Mutex, PoisonError},
};

use lettre::{
    AsyncSmtpTransport, AsyncTransport, Message as Email, Tokio1Executor,
    message::{Mailbox, header::ContentType},
};

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("`{0}` is not a valid email address")]
    Address(String),
    #[error("`SMTP_URL` is not valid")]
    SmtpUrl(#[source] lettre::transport::smtp::Error),
    #[error("could not build the message")]
    Build(#[from] lettre::error::Error),
    #[error("could not send the message")]
    Send(#[from] lettre::transport::smtp::Error),
}

/// An email to one person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub to: String,
    pub subject: String,
    pub text: String,
}

#[derive(Clone)]
enum Transport {
    Smtp(AsyncSmtpTransport<Tokio1Executor>),
    Log,
    Memory(Outbox),
}

/// Sends email. Cheap to clone.
#[derive(Clone)]
pub struct Mailer {
    from: String,
    transport: Transport,
}

/// The messages a memory mailer has been asked to send.
#[derive(Clone, Default)]
pub struct Outbox(Arc<Mutex<Vec<Message>>>);

impl Outbox {
    pub fn messages(&self) -> Vec<Message> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

const DEFAULT_FROM: &str = "rustpal@localhost";

impl Mailer {
    /// SMTP if `SMTP_URL` is set (such as `smtp://user:pass@host:587`),
    /// otherwise `Log`. `MAIL_FROM` is the sender address.
    pub fn from_env() -> Result<Self> {
        let from = env::var("MAIL_FROM").unwrap_or_else(|_| DEFAULT_FROM.to_owned());
        let Ok(url) = env::var("SMTP_URL") else {
            return Ok(Self::log(&from));
        };
        Self::smtp(&url, &from)
    }

    /// Sends through the SMTP server at `url`.
    pub fn smtp(url: &str, from: &str) -> Result<Self> {
        mailbox(from)?;
        let transport = AsyncSmtpTransport::<Tokio1Executor>::from_url(url)
            .map_err(Error::SmtpUrl)?
            .build();
        Ok(Self {
            from: from.to_owned(),
            transport: Transport::Smtp(transport),
        })
    }

    /// Writes messages to the log instead of sending them. For development.
    pub fn log(from: &str) -> Self {
        Self {
            from: from.to_owned(),
            transport: Transport::Log,
        }
    }

    /// Keeps messages in memory, for tests. Returns the mailer and its outbox.
    pub fn memory() -> (Self, Outbox) {
        let outbox = Outbox::default();
        let mailer = Self {
            from: DEFAULT_FROM.to_owned(),
            transport: Transport::Memory(outbox.clone()),
        };
        (mailer, outbox)
    }

    pub async fn send(&self, message: Message) -> Result<()> {
        match &self.transport {
            Transport::Smtp(smtp) => {
                smtp.send(build(&self.from, &message)?).await?;
            }
            Transport::Log => {
                tracing::info!(
                    "email to {}\nSubject: {}\n\n{}",
                    message.to,
                    message.subject,
                    message.text
                );
            }
            Transport::Memory(outbox) => {
                // Same checks as for a real message, so tests catch bad addresses.
                build(&self.from, &message)?;
                outbox
                    .0
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(message);
            }
        }
        Ok(())
    }
}

fn mailbox(address: &str) -> Result<Mailbox> {
    address
        .parse()
        .map_err(|_| Error::Address(address.to_owned()))
}

fn build(from: &str, message: &Message) -> Result<Email> {
    Ok(Email::builder()
        .from(mailbox(from)?)
        .to(mailbox(&message.to)?)
        .subject(message.subject.clone())
        .header(ContentType::TEXT_PLAIN)
        .body(message.text.clone())?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(to: &str) -> Message {
        Message {
            to: to.to_owned(),
            subject: "Hello".to_owned(),
            text: "Body".to_owned(),
        }
    }

    #[test]
    fn a_message_is_built_with_sender_recipient_and_subject() {
        let email = build("site@example.com", &message("ann@example.com")).unwrap();
        let text = String::from_utf8(email.formatted()).unwrap();
        assert!(text.contains("From: site@example.com"));
        assert!(text.contains("To: ann@example.com"));
        assert!(text.contains("Subject: Hello"));
        assert!(text.contains("text/plain"));
    }

    #[test]
    fn a_header_cannot_be_injected_through_the_subject() {
        let mut bad = message("ann@example.com");
        bad.subject = "Hi\r\nBcc: evil@example.com".to_owned();
        let email = build("site@example.com", &bad).unwrap();
        let text = String::from_utf8(email.formatted()).unwrap();
        assert!(!text.contains("\r\nBcc:"));
    }

    #[test]
    fn a_bad_address_is_refused() {
        assert!(matches!(
            build("site@example.com", &message("not an address")),
            Err(Error::Address(_))
        ));
        assert!(build("nonsense", &message("ann@example.com")).is_err());
    }

    #[tokio::test]
    async fn the_memory_mailer_keeps_what_it_is_given() {
        let (mailer, outbox) = Mailer::memory();
        mailer.send(message("ann@example.com")).await.unwrap();
        assert_eq!(outbox.messages(), vec![message("ann@example.com")]);
        assert!(mailer.send(message("bad address")).await.is_err());
        assert_eq!(outbox.messages().len(), 1);
    }

    #[tokio::test]
    async fn the_log_mailer_accepts_messages() {
        Mailer::log("site@example.com")
            .send(message("ann@example.com"))
            .await
            .unwrap();
    }

    #[test]
    fn an_smtp_address_is_checked() {
        assert!(Mailer::smtp("smtp://user:pass@mail.example.com:587", "a@example.com").is_ok());
        assert!(Mailer::smtp("not a url", "a@example.com").is_err());
    }
}
