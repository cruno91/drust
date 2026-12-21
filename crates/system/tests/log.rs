#![allow(clippy::unwrap_used)]

use std::time::Duration;

use rustpal_system::{LogFilter, log_entries, log_layer};
use sqlx::PgPool;
use tracing_subscriber::layer::SubscriberExt;

async fn messages(db: &PgPool, filter: LogFilter) -> Vec<String> {
    let (entries, _) = log_entries(db, &filter).await.unwrap();
    entries.into_iter().map(|entry| entry.message).collect()
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn warnings_and_audit_events_are_stored_but_other_events_are_not(db: PgPool) {
    let (layer, writer) = log_layer();
    let (stop, stopped) = tokio::sync::watch::channel(false);
    let subscriber = tracing_subscriber::registry().with(layer);
    // Events before the writer starts wait in the queue.
    tracing::subscriber::with_default(subscriber, || {
        tracing::info!("not kept");
        tracing::debug!("not kept either");
        tracing::info!(target: "other", "also not kept");
        tracing::info!(target: "audit", user = "admin", "logged in");
        tracing::warn!("careful");
        tracing::error!(code = 7, "broken");
    });
    let writer = tokio::spawn(writer.run(db.clone(), stopped));
    stop.send_replace(true);
    writer.await.unwrap();

    let all = messages(&db, LogFilter::default()).await;
    assert_eq!(all.len(), 3);
    assert_eq!(all, ["broken", "careful", "logged in"]);

    let errors = LogFilter {
        level: Some("error".into()),
        ..LogFilter::default()
    };
    assert_eq!(messages(&db, errors).await, ["broken"]);
    let search = LogFilter {
        search: Some("LOGGED".into()),
        ..LogFilter::default()
    };
    assert_eq!(messages(&db, search).await, ["logged in"]);

    let (entries, _) = log_entries(&db, &LogFilter::default()).await.unwrap();
    assert_eq!(entries[0].fields["code"], 7);
    assert_eq!(entries[2].fields["user"], "admin");
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn entries_are_written_while_the_writer_runs(db: PgPool) {
    let (layer, writer) = log_layer();
    let (stop, stopped) = tokio::sync::watch::channel(false);
    let writer = tokio::spawn(writer.run(db.clone(), stopped));
    let subscriber = tracing_subscriber::registry().with(layer);
    tracing::subscriber::with_default(subscriber, || tracing::warn!("live"));
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(messages(&db, LogFilter::default()).await, ["live"]);
    stop.send_replace(true);
    writer.await.unwrap();
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn the_log_is_paged_fifty_at_a_time(db: PgPool) {
    sqlx::query!(
        "INSERT INTO log_entries (level, target, message)
        SELECT 'WARN', 't', 'entry ' || n FROM generate_series(1, 120) AS n"
    )
    .execute(&db)
    .await
    .unwrap();
    let page = |page| LogFilter {
        page,
        ..LogFilter::default()
    };
    let (first, more) = log_entries(&db, &page(1)).await.unwrap();
    assert_eq!((first.len(), more), (50, true));
    let (third, more) = log_entries(&db, &page(3)).await.unwrap();
    assert_eq!((third.len(), more), (20, false));
    assert_eq!(first[0].message, "entry 120");
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn huge_messages_and_values_are_cut(db: PgPool) {
    let (layer, writer) = log_layer();
    let (stop, stopped) = tokio::sync::watch::channel(false);
    let subscriber = tracing_subscriber::registry().with(layer);
    let huge = "y".repeat(1_000_000);
    tracing::subscriber::with_default(subscriber, || {
        tracing::warn!(value = %huge, "{huge}");
    });
    let writer = tokio::spawn(writer.run(db.clone(), stopped));
    stop.send_replace(true);
    writer.await.unwrap();
    let (entries, _) = log_entries(&db, &LogFilter::default()).await.unwrap();
    assert!(entries[0].message.chars().count() <= 2_001);
    assert!(entries[0].fields["value"].as_str().unwrap().chars().count() <= 501);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn pruning_keeps_the_newest_hundred_thousand_rows(db: PgPool) {
    sqlx::query!(
        "INSERT INTO log_entries (level, target, message)
        SELECT 'WARN', 't', 'entry' FROM generate_series(1, 100005)"
    )
    .execute(&db)
    .await
    .unwrap();
    let mut system = rustpal_system::System::new(db.clone());
    for task in rustpal_system::built_in_tasks(&db) {
        system.add_task(task);
    }
    system.tick().await.unwrap();
    let count = sqlx::query_scalar!("SELECT count(*) FROM log_entries")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(count, Some(100_000));
}
