//! Sends to a Mailpit that only accepts encrypted connections, with a
//! certificate from a test authority. Needs Mailpit and that certificate, so it
//! only runs when asked for: see "Email and accounts" in the README.
//!
//! The real transport trusts the public authorities only, and must keep doing
//! so, so `Mailer` has to refuse this server's certificate: that shows that
//! `smtps://` and `?tls=required` encrypt and check who they talk to. To see
//! that a message arrives over each kind of encryption, the delivery tests use
//! lettre directly and trust the test authority for that one connection.
#![allow(clippy::unwrap_used)]

use std::{env, fs};

use lettre::{
    AsyncSmtpTransport, AsyncTransport, Message as Email, Tokio1Executor,
    transport::smtp::client::{Certificate, Tls, TlsParameters},
};
use rustpal_mail::{Mailer, Message};
use serde_json::Value;

const HOST: &str = "localhost";

fn port() -> u16 {
    env::var("MAILPIT_TLS_PORT")
        .map(|port| port.parse().unwrap())
        .unwrap_or(51027)
}

fn api() -> String {
    env::var("MAILPIT_API_URL").unwrap_or_else(|_| "http://127.0.0.1:58027".into())
}

/// The test authority, as a file path in `MAILPIT_CA_FILE`.
fn authority() -> Certificate {
    let path = env::var("MAILPIT_CA_FILE").unwrap_or_default();
    assert!(!path.is_empty(), "set MAILPIT_CA_FILE, see the README");
    Certificate::from_pem(&fs::read(path).unwrap()).unwrap()
}

fn message() -> Message {
    Message {
        to: "ann@example.org".into(),
        subject: "Encrypted".into(),
        text: "Hello over TLS\n".into(),
    }
}

async fn empty_inbox() {
    reqwest::Client::new()
        .delete(format!("{}/api/v1/messages", api()))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
}

async fn received() -> usize {
    let list: Value = reqwest::get(format!("{}/api/v1/messages", api()))
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    list["messages"].as_array().unwrap().len()
}

/// Sends with lettre, trusting the test authority.
async fn deliver(tls: fn(TlsParameters) -> Tls) {
    let parameters = TlsParameters::builder(HOST.into())
        .add_root_certificate(authority())
        .build_rustls()
        .unwrap();
    let transport = AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(HOST)
        .port(port())
        .tls(tls(parameters))
        .build();
    let email = Email::builder()
        .from("site@example.com".parse().unwrap())
        .to("ann@example.org".parse().unwrap())
        .subject("Encrypted")
        .body("Hello over TLS\n".to_owned())
        .unwrap();
    transport.send(email).await.unwrap();
}

/// What `Mailer` does with a server whose certificate the public authorities
/// did not sign: it refuses, and nothing is delivered.
async fn refused(url: String) {
    empty_inbox().await;
    let mailer = Mailer::smtp(&url, "site@example.com").unwrap();
    let error = mailer.send(message()).await.unwrap_err();
    // The certificate itself is what fails, not a handshake that went wrong
    // for another reason, such as the wrong port.
    let text = format!("{error:?}").to_lowercase();
    assert!(text.contains("unknownissuer"), "{text}");
    assert_eq!(received().await, 0);
}

#[tokio::test]
#[ignore = "needs Mailpit with STARTTLS required: see the README"]
async fn starttls_is_required_and_the_certificate_is_checked() {
    // Over plain text the server refuses to take a message.
    empty_inbox().await;
    let plain = format!("smtp://{HOST}:{}", port());
    let mailer = Mailer::smtp(&plain, "site@example.com").unwrap();
    let error = mailer.send(message()).await.unwrap_err();
    assert!(
        format!("{error:?}").to_lowercase().contains("starttls"),
        "{error:?}"
    );
    assert_eq!(received().await, 0);

    // `?tls=required` starts encryption, and the server's certificate is checked.
    refused(format!("smtp://{HOST}:{}?tls=required", port())).await;

    // With the authority trusted, a message arrives over STARTTLS.
    empty_inbox().await;
    deliver(Tls::Required).await;
    assert_eq!(received().await, 1);
}

#[tokio::test]
#[ignore = "needs Mailpit with TLS on the whole connection: see the README"]
async fn smtps_encrypts_the_whole_connection_and_the_certificate_is_checked() {
    refused(format!("smtps://{HOST}:{}", port())).await;
    empty_inbox().await;
    deliver(Tls::Wrapper).await;
    assert_eq!(received().await, 1);
}
