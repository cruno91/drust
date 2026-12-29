#![allow(clippy::unwrap_used)]

use rustpal_extend::{
    Module,
    mail::{MailModule, send_later},
};
use rustpal_mail::{Mailer, Message};
use rustpal_system::{System, failed_jobs as failed, job_counts};
use sqlx::PgPool;

const LINK: &str = "https://example.com/user/reset/SECRET-TOKEN-1234";

fn message() -> Message {
    Message {
        to: "ann@example.com".to_owned(),
        subject: "Reset your password".to_owned(),
        text: format!("Open this link:\n\n{LINK}\n"),
    }
}

fn system(db: &PgPool, mailer: Mailer) -> System {
    let mut system = System::new(db.clone());
    for handler in MailModule(mailer).job_handlers() {
        system.register_job(handler).unwrap();
    }
    system
}

async fn queue(db: &PgPool) -> i64 {
    let mut connection = db.acquire().await.unwrap();
    send_later(&mut connection, message()).await.unwrap()
}

/// Rows of the job table that still hold the link, anywhere.
async fn rows_with_link(db: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM jobs WHERE jobs::text LIKE '%SECRET-TOKEN-1234%'")
        .fetch_one(db)
        .await
        .unwrap()
}

/// A mail server that nobody listens to.
fn broken() -> Mailer {
    Mailer::smtp("smtp://127.0.0.1:1", "site@example.com").unwrap()
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_message_is_sent_through_the_queue(db: PgPool) {
    let (mailer, outbox) = Mailer::memory();
    let system = system(&db, mailer);
    queue(&db).await;
    // Nothing is sent until the job runs, and the link waits in the job.
    assert!(outbox.messages().is_empty());
    assert_eq!(rows_with_link(&db).await, 1);
    system.tick().await.unwrap();
    assert_eq!(outbox.messages(), vec![message()]);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_sent_message_leaves_no_row_with_the_link(db: PgPool) {
    let (mailer, _) = Mailer::memory();
    let system = system(&db, mailer);
    queue(&db).await;
    system.tick().await.unwrap();
    assert_eq!(rows_with_link(&db).await, 0);
    let all: i64 = sqlx::query_scalar("SELECT count(*) FROM jobs")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(all, 0);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_message_that_cannot_be_sent_is_tried_again(db: PgPool) {
    let system = system(&db, broken());
    queue(&db).await;
    system.tick().await.unwrap();
    let counts = job_counts(&db).await.unwrap();
    assert_eq!((counts.waiting, counts.failed), (1, 0));
    // The link is kept while the job waits for its next try.
    assert_eq!(rows_with_link(&db).await, 1);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_message_that_failed_for_good_loses_its_text(db: PgPool) {
    let system = system(&db, broken());
    queue(&db).await;
    for _ in 0..5 {
        sqlx::query("UPDATE jobs SET run_at = now()")
            .execute(&db)
            .await
            .unwrap();
        system.tick().await.unwrap();
    }
    assert_eq!(rows_with_link(&db).await, 0);
    let jobs = failed(&db).await.unwrap();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].kind, "send_email");
    // The reason is kept, not only "could not send the message".
    let error = jobs[0].last_error.clone().unwrap();
    assert!(error.len() > "could not send the message".len(), "{error}");
    assert!(error.starts_with("could not send the message: "), "{error}");
    let payload: serde_json::Value = sqlx::query_scalar("SELECT payload FROM jobs")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(payload["to"], "ann@example.com");
    assert_eq!(payload["subject"], "Reset your password");
    assert_eq!(payload["text"], "");
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_retry_of_a_message_without_text_fails_instead_of_sending_nothing(db: PgPool) {
    let (mailer, outbox) = Mailer::memory();
    let system = system(&db, mailer);
    let id = queue(&db).await;
    sqlx::query("UPDATE jobs SET payload = jsonb_set(payload, '{text}', '\"\"'), attempts = 0")
        .execute(&db)
        .await
        .unwrap();
    system.tick().await.unwrap();
    assert!(outbox.messages().is_empty());
    let error: Option<String> = sqlx::query_scalar("SELECT last_error FROM jobs WHERE id = $1")
        .bind(id)
        .fetch_one(&db)
        .await
        .unwrap();
    assert!(error.unwrap().contains("removed"));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_job_abandoned_during_its_last_try_loses_the_text_too(db: PgPool) {
    let system = system(&db, broken());
    queue(&db).await;
    // A server that stopped in the middle of the last try.
    sqlx::query(
        "UPDATE jobs SET attempts = max_attempts, locked_until = now() - interval '1 minute'",
    )
    .execute(&db)
    .await
    .unwrap();
    system.tick().await.unwrap();
    assert_eq!(rows_with_link(&db).await, 0);
    assert_eq!(failed(&db).await.unwrap().len(), 1);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_retry_of_a_blanked_message_still_reports_the_original_error(db: PgPool) {
    let system = system(&db, broken());
    let id = queue(&db).await;
    for _ in 0..5 {
        sqlx::query("UPDATE jobs SET run_at = now()")
            .execute(&db)
            .await
            .unwrap();
        system.tick().await.unwrap();
    }
    let first = failed(&db).await.unwrap()[0].last_error.clone().unwrap();
    rustpal_system::retry(&db, id).await.unwrap();
    system.tick().await.unwrap();
    let error: String = sqlx::query_scalar("SELECT last_error FROM jobs WHERE id = $1")
        .bind(id)
        .fetch_one(&db)
        .await
        .unwrap();
    assert!(
        error.contains("removed") && error.contains(&first),
        "{error}"
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_job_of_an_unknown_kind_loses_its_data_after_its_last_try(db: PgPool) {
    // No handler is registered for the kind, as on a server that is older.
    let system = System::new(db.clone());
    queue(&db).await;
    for _ in 0..5 {
        sqlx::query("UPDATE jobs SET run_at = now()")
            .execute(&db)
            .await
            .unwrap();
        system.tick().await.unwrap();
    }
    assert_eq!(rows_with_link(&db).await, 0);
    assert_eq!(failed(&db).await.unwrap().len(), 1);
}
