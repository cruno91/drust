//! Sends through a real SMTP server and reads the message back. Needs Mailpit,
//! so it only runs when asked for: see "Email and accounts" in the README.
#![allow(clippy::unwrap_used)]

use std::env;

use rustpal_mail::{Mailer, Message};
use serde_json::Value;

// Longer than a line of email can be, so that it has to be wrapped on the way.
const LINK: &str = "https://example.com/user/reset/AbC123-_xyz~0123456789012345678901234567890123456789012345678901234567890123456789012345678901234567890?a=1&b=2";

#[tokio::test]
#[ignore = "needs Mailpit: see the README"]
async fn a_message_arrives_at_a_real_smtp_server_intact() {
    let smtp = env::var("MAILPIT_SMTP_URL").unwrap_or_else(|_| "smtp://127.0.0.1:51025".into());
    let api = env::var("MAILPIT_API_URL").unwrap_or_else(|_| "http://127.0.0.1:58025".into());
    let http = reqwest::Client::new();
    http.delete(format!("{api}/api/v1/messages"))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();

    // Configured the way the README says: an `smtp://` address and a sender.
    let mailer = Mailer::smtp(&smtp, "Example site <site@example.com>").unwrap();
    let text =
        format!("Hello Ann,\n\nOpen this link within an hour:\n\n{LINK}\n\nThanks, é ü 日本\n");
    mailer
        .send(Message {
            to: "ann@example.org".into(),
            subject: "Reset your password on Example".into(),
            text: text.clone(),
        })
        .await
        .unwrap();

    let list: Value = http
        .get(format!("{api}/api/v1/messages"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(list["messages"].as_array().unwrap().len(), 1);
    let id = list["messages"][0]["ID"].as_str().unwrap();
    let message: Value = http
        .get(format!("{api}/api/v1/message/{id}"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();

    assert_eq!(message["To"][0]["Address"], "ann@example.org");
    assert_eq!(message["From"]["Address"], "site@example.com");
    assert_eq!(message["From"]["Name"], "Example site");
    assert_eq!(message["Subject"], "Reset your password on Example");
    let body = message["Text"].as_str().unwrap();
    assert_eq!(body.replace("\r\n", "\n").trim_end(), text.trim_end());
    assert!(body.contains(LINK), "the link was changed: {body}");
}
