#![allow(clippy::unwrap_used)]

use std::sync::{Arc, Mutex};

use rustpal_core::{ContentEvent, ContentEventKind, ContentSubscriber, EntityId, SecretKey};
use rustpal_system::{JobHandler, ScheduledTask, Severity, StatusCheck};
use rustpal_webhooks::{
    Deliver, Error, Form, Key, Prune, Subscriber, WebhookStatus, Webhooks, sign,
};
use sqlx::PgPool;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

/// A website that records what it is sent and always gives the same answer.
struct Receiver {
    address: String,
    requests: Arc<Mutex<Vec<String>>>,
}

async fn receiver(answer: &'static str) -> Receiver {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let requests = Arc::new(Mutex::new(vec![]));
    let seen = requests.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                return;
            };
            let seen = seen.clone();
            tokio::spawn(async move {
                let mut text = vec![];
                let mut buffer = [0u8; 4096];
                loop {
                    let Ok(read) = stream.read(&mut buffer).await else {
                        return;
                    };
                    text.extend_from_slice(&buffer[..read]);
                    let request = String::from_utf8_lossy(&text).into_owned();
                    if let Some((head, body)) = request.split_once("\r\n\r\n") {
                        let length = head
                            .lines()
                            .find_map(|line| {
                                line.to_ascii_lowercase()
                                    .strip_prefix("content-length: ")
                                    .and_then(|n| n.trim().parse::<usize>().ok())
                            })
                            .unwrap_or(0);
                        if body.len() >= length {
                            seen.lock().unwrap().push(request);
                            break;
                        }
                    }
                    if read == 0 {
                        return;
                    }
                }
                drop(stream.write_all(answer.as_bytes()).await);
            });
        }
    });
    Receiver { address, requests }
}

const OK: &str = "HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\nok";
const BROKEN: &str =
    "HTTP/1.1 500 Internal Server Error\r\ncontent-length: 0\r\nconnection: close\r\n\r\n";

fn key() -> Key {
    Key::Ready(SecretKey::parse("MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY=").unwrap())
}

fn hooks(db: &PgPool) -> Webhooks {
    Webhooks::new(db.clone(), key(), true)
}

fn form(url: &str) -> Form {
    Form {
        label: "Rebuild".into(),
        url: url.into(),
        events: vec!["content.published".into(), "content.deleted".into()],
        content_types: vec![],
        active: true,
    }
}

fn event(kind: ContentEventKind, content_type: &str) -> ContentEvent {
    ContentEvent::now(
        kind,
        EntityId(7),
        "6d1f0a54-0000-4000-8000-000000000001".into(),
        content_type.into(),
        Some(3),
        true,
        Some(1),
    )
}

/// Queues the event for the webhooks, and returns the delivery jobs.
async fn queue(db: &PgPool, hooks: &Webhooks, event: &ContentEvent) -> Vec<serde_json::Value> {
    sqlx::query!("DELETE FROM jobs").execute(db).await.unwrap();
    Subscriber(hooks.clone()).handle(event).await.unwrap();
    sqlx::query_scalar!("SELECT payload FROM jobs WHERE kind = 'webhook.deliver' ORDER BY id")
        .fetch_all(db)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_request_is_signed_and_has_no_field_values(db: PgPool) {
    let site = receiver(OK).await;
    let hooks = hooks(&db);
    let (webhook, secret) = hooks.create(&form(&site.address)).await.unwrap();
    let jobs = queue(&db, &hooks, &event(ContentEventKind::Published, "page")).await;
    assert_eq!(jobs.len(), 1);
    Deliver(hooks.clone()).run(jobs[0].clone()).await.unwrap();

    let request = site.requests.lock().unwrap()[0].clone();
    let (head, body) = request.split_once("\r\n\r\n").unwrap();
    let header = |name: &str| {
        head.lines()
            .find_map(|line| {
                let (key, value) = line.split_once(": ")?;
                key.eq_ignore_ascii_case(name).then(|| value.to_owned())
            })
            .unwrap()
    };
    let timestamp: i64 = header("webhook-timestamp").parse().unwrap();
    let expected = sign::sign(&secret, &header("webhook-id"), timestamp, body.as_bytes());
    assert_eq!(Some(header("webhook-signature")), expected);
    let body: serde_json::Value = serde_json::from_str(body).unwrap();
    assert_eq!(body["type"], "content.published");
    assert_eq!(body["id"], "6d1f0a54-0000-4000-8000-000000000001");
    assert_eq!(body["content_type"], "page");
    assert!(body.get("fields").is_none() && body.get("title").is_none());

    let tries = hooks.deliveries(webhook.id, 10).await.unwrap();
    assert_eq!(tries.len(), 1);
    assert_eq!(tries[0].status, Some(200));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_redirect_is_not_followed(db: PgPool) {
    let target = receiver(OK).await;
    let answer: &'static str = Box::leak(
        format!(
            "HTTP/1.1 302 Found\r\nlocation: {}/elsewhere\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
            target.address
        )
        .into_boxed_str(),
    );
    let site = receiver(answer).await;
    let hooks = hooks(&db);
    let (webhook, _) = hooks.create(&form(&site.address)).await.unwrap();
    let jobs = queue(&db, &hooks, &event(ContentEventKind::Published, "page")).await;
    let result = Deliver(hooks.clone()).run(jobs[0].clone()).await;
    assert!(result.is_err());
    assert!(target.requests.lock().unwrap().is_empty());
    let tries = hooks.deliveries(webhook.id, 10).await.unwrap();
    assert_eq!(tries[0].status, Some(302));
    assert!(tries[0].error.as_deref().unwrap().contains("Redirects"));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_failed_request_is_recorded_and_the_job_fails_so_that_it_is_tried_again(db: PgPool) {
    let site = receiver(BROKEN).await;
    let hooks = hooks(&db);
    let (webhook, _) = hooks.create(&form(&site.address)).await.unwrap();
    queue(&db, &hooks, &event(ContentEventKind::Deleted, "page")).await;

    // Through the job queue, which tries again with a delay.
    let mut system = rustpal_system::System::new(db.clone());
    system.register_job(Deliver::handler(&hooks)).unwrap();
    system.tick().await.unwrap();
    let job = sqlx::query!("SELECT attempts, last_error FROM jobs WHERE kind = 'webhook.deliver'")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(job.attempts, 1);
    assert!(job.last_error.unwrap().contains("500"));
    let tries = hooks.deliveries(webhook.id, 10).await.unwrap();
    assert_eq!(tries[0].status, Some(500));

    let check = WebhookStatus(hooks.clone()).check().await;
    assert_eq!(check[0].severity, Severity::Fine);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn private_addresses_are_refused_when_saving_and_when_sending(db: PgPool) {
    let strict = Webhooks::new(db.clone(), key(), false);
    for url in [
        "https://127.0.0.1/hook",
        "https://localhost/hook",
        "https://10.0.0.1/hook",
        "https://169.254.169.254/",
        "http://example.com/hook",
    ] {
        let Err(Error::Invalid(errors)) = strict.create(&form(url)).await else {
            panic!("{url} was accepted");
        };
        assert!(errors.contains_key("url"), "{url}");
    }
    // A row that is already there, for example from before an address changed.
    let (webhook, _) = hooks(&db)
        .create(&form("https://127.0.0.1:9/hook"))
        .await
        .unwrap();
    let jobs = queue(&db, &strict, &event(ContentEventKind::Deleted, "page")).await;
    let result = Deliver(strict.clone()).run(jobs[0].clone()).await;
    assert!(result.is_err());
    let tries = strict.deliveries(webhook.id, 10).await.unwrap();
    assert_eq!(tries[0].status, None);
    assert!(
        tries[0]
            .error
            .as_deref()
            .unwrap()
            .contains("private network")
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn without_a_key_webhooks_are_off(db: PgPool) {
    for key in [Key::Missing, Key::Invalid] {
        let off = Webhooks::new(db.clone(), key, true);
        assert!(matches!(
            off.create(&form("http://127.0.0.1:9/")).await,
            Err(Error::Off)
        ));
        assert!(!Subscriber(off.clone()).wants(&event(ContentEventKind::Published, "page")));
        let check = WebhookStatus(off).check().await;
        assert_eq!(check[0].severity, Severity::Problem);
        assert!(check[0].message.contains("SECRET_KEY"));
    }
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn the_secret_is_stored_encrypted_and_shown_only_when_it_is_made(db: PgPool) {
    let hooks = hooks(&db);
    let (webhook, secret) = hooks.create(&form("http://127.0.0.1:9/")).await.unwrap();
    assert!(secret.starts_with("whsec_"));
    let stored = sqlx::query_scalar!("SELECT secret FROM webhook WHERE id = $1", webhook.id)
        .fetch_one(&db)
        .await
        .unwrap();
    assert!(!String::from_utf8_lossy(&stored).contains(&secret));
    let shown = serde_json::to_string(&hooks.list().await.unwrap()).unwrap();
    assert!(!shown.contains(&secret) && !shown.contains("whsec_"));

    let newer = hooks.new_secret(webhook.id).await.unwrap();
    assert_ne!(newer, secret);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_webhook_gets_only_the_events_and_types_it_chose(db: PgPool) {
    let hooks = hooks(&db);
    let mut only_articles = form("http://127.0.0.1:9/a");
    only_articles.content_types = vec!["article".into()];
    hooks.create(&only_articles).await.unwrap();
    let mut off = form("http://127.0.0.1:9/b");
    off.active = false;
    hooks.create(&off).await.unwrap();

    assert_eq!(
        queue(&db, &hooks, &event(ContentEventKind::Published, "article"))
            .await
            .len(),
        1
    );
    assert_eq!(
        queue(&db, &hooks, &event(ContentEventKind::Published, "page"))
            .await
            .len(),
        0
    );
    assert_eq!(
        queue(&db, &hooks, &event(ContentEventKind::Updated, "article"))
            .await
            .len(),
        0
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn only_the_last_hundred_deliveries_are_kept(db: PgPool) {
    let hooks = hooks(&db);
    let (webhook, _) = hooks.create(&form("http://127.0.0.1:9/")).await.unwrap();
    sqlx::query!(
        "INSERT INTO webhook_delivery (webhook_id, event, status)
        SELECT $1, '{}', 200 FROM generate_series(1, 130)",
        webhook.id
    )
    .execute(&db)
    .await
    .unwrap();
    Prune(hooks.clone()).run().await.unwrap();
    assert_eq!(hooks.deliveries(webhook.id, 500).await.unwrap().len(), 100);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn five_failures_in_a_row_make_the_status_page_warn(db: PgPool) {
    let hooks = hooks(&db);
    let (webhook, _) = hooks.create(&form("http://127.0.0.1:9/")).await.unwrap();
    sqlx::query!(
        "INSERT INTO webhook_delivery (webhook_id, event, status)
        SELECT $1, '{}', 500 FROM generate_series(1, 5)",
        webhook.id
    )
    .execute(&db)
    .await
    .unwrap();
    let check = WebhookStatus(hooks).check().await;
    assert_eq!(check[0].severity, Severity::Warning);
    assert!(check[0].message.contains("Rebuild"));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn handling_an_event_again_gives_the_same_message_id_and_other_events_another(db: PgPool) {
    let hooks = hooks(&db);
    hooks.create(&form("http://127.0.0.1:9/")).await.unwrap();
    hooks.create(&form("http://127.0.0.1:9/two")).await.unwrap();
    let published = event(ContentEventKind::Published, "page");
    let first = queue(&db, &hooks, &published).await;
    let again = queue(&db, &hooks, &published).await;
    assert_eq!(first.len(), 2);
    let ids = |jobs: &[serde_json::Value]| -> Vec<String> {
        jobs.iter()
            .map(|job| job["message"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(ids(&first), ids(&again));
    // Another webhook or another event is another message.
    assert_ne!(ids(&first)[0], ids(&first)[1]);
    let mut other = published.clone();
    other.revision = Some(4);
    assert_ne!(ids(&queue(&db, &hooks, &other).await), ids(&first));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn the_status_page_warns_while_private_addresses_are_allowed(db: PgPool) {
    let on = WebhookStatus(Webhooks::new(db.clone(), key(), true))
        .check()
        .await;
    assert!(on.iter().any(|check| check.severity == Severity::Warning
        && check.message.contains("WEBHOOKS_ALLOW_PRIVATE")));
    let off = WebhookStatus(Webhooks::new(db.clone(), key(), false))
        .check()
        .await;
    assert!(
        off.iter()
            .all(|check| !check.message.contains("WEBHOOKS_ALLOW_PRIVATE"))
    );
}
