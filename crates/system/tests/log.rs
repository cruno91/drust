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

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn database_warnings_are_stored_but_only_a_few_at_a_time(db: PgPool) {
    let (layer, writer) = log_layer();
    let (stop, stopped) = tokio::sync::watch::channel(false);
    let subscriber = tracing_subscriber::registry().with(layer);
    tracing::subscriber::with_default(subscriber, || {
        for n in 0..50 {
            tracing::warn!(target: "sqlx::pool", "pool timed out {n}");
        }
        // Statements that are only logged, not warned about, stay out.
        tracing::debug!(target: "sqlx::query", "SELECT 1");
    });
    let writer = tokio::spawn(writer.run(db.clone(), stopped));
    stop.send_replace(true);
    writer.await.unwrap();

    let all = messages(&db, LogFilter::default()).await;
    assert_eq!(
        all.iter()
            .filter(|m| m.starts_with("pool timed out"))
            .count(),
        20
    );
    assert!(all.contains(&"30 more database warnings were left out of the log".to_owned()));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_full_queue_drops_entries_without_waiting_and_logs_the_count_later(db: PgPool) {
    let (layer, writer) = log_layer();
    let (stop, stopped) = tokio::sync::watch::channel(false);
    let subscriber = tracing_subscriber::registry().with(layer);
    // Nothing reads the queue yet, and the closure cannot wait: if a full
    // queue made a sender wait, this would never return.
    let started = std::time::Instant::now();
    tracing::subscriber::with_default(subscriber, || {
        for n in 0..10_050 {
            tracing::warn!("entry {n}");
        }
    });
    assert!(started.elapsed() < Duration::from_secs(10));

    let writer = tokio::spawn(writer.run(db.clone(), stopped));
    stop.send_replace(true);
    writer.await.unwrap();

    let search = LogFilter {
        search: Some("log entries were lost".into()),
        ..LogFilter::default()
    };
    assert_eq!(
        messages(&db, search).await,
        ["50 log entries were lost because the log was too busy"]
    );
    let kept: i64 =
        sqlx::query_scalar("SELECT count(*) FROM log_entries WHERE message LIKE 'entry %'")
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(kept, 10_000);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn what_the_driver_says_about_writing_the_log_is_not_written_to_the_log(db: PgPool) {
    use sqlx::{ConnectOptions, postgres::PgPoolOptions};
    use tracing::instrument::WithSubscriber;

    // Every statement is "slow", so the driver warns about the writer's own insert.
    let options = (*db.connect_options())
        .clone()
        .log_slow_statements(log::LevelFilter::Warn, Duration::ZERO);
    let noisy = PgPoolOptions::new().connect_with(options).await.unwrap();

    let (layer, writer) = log_layer();
    let (stop, stopped) = tokio::sync::watch::channel(false);
    let dispatch = tracing::Dispatch::new(tracing_subscriber::registry().with(layer));
    let writer = tokio::spawn(writer.run(noisy, stopped).with_subscriber(dispatch.clone()));
    tracing::dispatcher::with_default(&dispatch, || tracing::warn!("live"));
    tokio::time::sleep(Duration::from_millis(3500)).await;
    stop.send_replace(true);
    writer.await.unwrap();

    assert_eq!(messages(&db, LogFilter::default()).await, ["live"]);
}
