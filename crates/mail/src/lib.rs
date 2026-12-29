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
    #[error(
        "`SMTP_URL` has a password but does not encrypt the connection: use `smtps://` or add \
         `?tls=required`"
    )]
    Insecure,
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
    Smtp(AsyncSmtpTransport<Tokio1Executor>, String),
    Log,
    Memory(Outbox),
}

/// Where a mailer sends messages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Destination {
    /// A mail server, by its host name.
    Smtp(String),
    /// The log, so nobody receives them.
    Log,
    /// Memory, for tests.
    Memory,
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
    /// Waits until at least `count` messages have been sent, for tests of code
    /// that sends in the background. Gives up after a few seconds.
    pub async fn wait_for(&self, count: usize) -> Vec<Message> {
        for _ in 0..500 {
            if self.messages().len() >= count {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        self.messages()
    }

    /// Waits for a message to this address, and returns the newest of them.
    pub async fn wait_for_to(&self, to: &str) -> Vec<Message> {
        for _ in 0..500 {
            if self.messages().iter().any(|message| message.to == to) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        self.messages()
    }

    /// Gives background sending a moment to finish, for tests that check that
    /// nothing was sent.
    pub async fn settle(&self) -> Vec<Message> {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        self.messages()
    }

    pub fn messages(&self) -> Vec<Message> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

/// A setting from the environment. An empty one counts as not set, as a
/// compose file leaves it when `.env` has no line for it.
fn setting(name: &str) -> Option<String> {
    present(env::var(name).ok())
}

fn present(value: Option<String>) -> Option<String> {
    value.filter(|value| !value.trim().is_empty())
}

const DEFAULT_FROM: &str = "rustpal@localhost";

impl Mailer {
    /// SMTP if `SMTP_URL` is set (such as `smtp://user:pass@host:587`),
    /// otherwise `Log`. `MAIL_FROM` is the sender address.
    pub fn from_env() -> Result<Self> {
        let from = setting("MAIL_FROM").unwrap_or_else(|| DEFAULT_FROM.to_owned());
        let Some(url) = setting("SMTP_URL") else {
            return Ok(Self::log(&from));
        };
        Self::smtp(&url, &from)
    }

    /// Sends through the SMTP server at `url`.
    pub fn smtp(url: &str, from: &str) -> Result<Self> {
        mailbox(from)?;
        check_tls(url)?;
        // Only the host: the address can hold a user name and a password.
        let host = url::Url::parse(url)
            .ok()
            .and_then(|url| url.host_str().map(str::to_owned))
            .unwrap_or_default();
        let transport = AsyncSmtpTransport::<Tokio1Executor>::from_url(url)
            .map_err(Error::SmtpUrl)?
            .build();
        Ok(Self {
            from: from.to_owned(),
            transport: Transport::Smtp(transport, host),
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

    /// Where messages go, for the status page. Never includes credentials.
    pub fn destination(&self) -> Destination {
        match &self.transport {
            Transport::Smtp(_, host) => Destination::Smtp(host.clone()),
            Transport::Log => Destination::Log,
            Transport::Memory(_) => Destination::Memory,
        }
    }

    pub async fn send(&self, message: Message) -> Result<()> {
        match &self.transport {
            Transport::Smtp(smtp, _) => {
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

/// Refuses to send a password over a connection that is not encrypted, unless
/// it stays on this computer. Reads the URL the way lettre does.
fn check_tls(url: &str) -> Result<()> {
    let Ok(url) = url::Url::parse(url) else {
        // Building the transport reports what is wrong with it.
        return Ok(());
    };
    if url.scheme() == "smtps" || url.password().is_none() {
        return Ok(());
    }
    let encrypted = url
        .query_pairs()
        .any(|(name, value)| name == "tls" && matches!(&*value, "required" | "wrapper"));
    let local = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
    if encrypted || local {
        Ok(())
    } else {
        Err(Error::Insecure)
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
    fn empty_settings_count_as_not_set() {
        assert_eq!(present(Some(String::new())), None);
        assert_eq!(
            present(Some("smtp://host".into())).as_deref(),
            Some("smtp://host")
        );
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
    fn a_password_needs_an_encrypted_connection() {
        let from = "a@example.com";
        for url in [
            "smtps://user:pass@mail.example.com:465",
            "smtp://user:pass@mail.example.com:587?tls=required",
            "smtp://user:pass@localhost:1025",
            "smtp://mail.example.com:25",
            "smtp://user@mail.example.com:25",
        ] {
            assert!(Mailer::smtp(url, from).is_ok(), "{url}");
        }
        for url in [
            "smtp://user:pass@mail.example.com:587",
            "smtp://user:pass@mail.example.com:587?tls=opportunistic",
            "smtp://user:pass@mail.example.com/?tls=required@x",
            "smtp://user:pass@mail.example.com#?tls=required",
        ] {
            assert!(
                matches!(Mailer::smtp(url, from), Err(Error::Insecure)),
                "{url}"
            );
        }
    }

    #[test]
    fn an_smtp_address_is_checked() {
        assert!(Mailer::smtp("smtps://user:pass@mail.example.com:465", "a@example.com").is_ok());
        assert!(Mailer::smtp("not a url", "a@example.com").is_err());
    }

    #[tokio::test]
    async fn the_destination_names_the_host_and_never_the_credentials() {
        let smtp = Mailer::smtp("smtps://user:pass@mail.example.com:465", "a@example.com").unwrap();
        assert_eq!(
            smtp.destination(),
            Destination::Smtp("mail.example.com".into())
        );
        assert_eq!(Mailer::log("a@example.com").destination(), Destination::Log);
        assert_eq!(Mailer::memory().0.destination(), Destination::Memory);
    }
}
