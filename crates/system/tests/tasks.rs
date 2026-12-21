#![allow(clippy::unwrap_used)]

use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use async_trait::async_trait;
use rustpal_system::{Result, ScheduledTask, System};
use sqlx::PgPool;

struct Counter(Arc<AtomicUsize>);

#[async_trait]
impl ScheduledTask for Counter {
    fn name(&self) -> &str {
        "counter"
    }
    fn every(&self) -> Duration {
        Duration::from_secs(3600)
    }
    async fn run(&self) -> Result<()> {
        self.0.fetch_add(1, Ordering::SeqCst);
        tokio::time::sleep(Duration::from_millis(50)).await;
        Ok(())
    }
}

fn system(db: &PgPool, runs: &Arc<AtomicUsize>) -> System {
    let mut system = System::new(db.clone());
    system.add_task(Arc::new(Counter(runs.clone())));
    system
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_task_runs_once_across_runners_and_again_after_its_interval(db: PgPool) {
    let runs = Arc::new(AtomicUsize::new(0));
    let mut running = Vec::new();
    for _ in 0..3 {
        let system = system(&db, &runs);
        running.push(tokio::spawn(async move { system.tick().await.unwrap() }));
    }
    for task in running {
        task.await.unwrap();
    }
    assert_eq!(runs.load(Ordering::SeqCst), 1);

    system(&db, &runs).tick().await.unwrap();
    assert_eq!(runs.load(Ordering::SeqCst), 1, "interval not over");

    sqlx::query!(
        "UPDATE scheduled_tasks SET last_run_at = now() - interval '2 hours' WHERE name = 'counter'"
    )
    .execute(&db)
    .await
    .unwrap();
    system(&db, &runs).tick().await.unwrap();
    assert_eq!(runs.load(Ordering::SeqCst), 2);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn built_in_tasks_delete_only_what_is_old(db: PgPool) {
    sqlx::query!("INSERT INTO log_entries (at, level, target, message) VALUES (now() - interval '31 days', 'WARN', 't', 'old'), (now() - interval '29 days', 'WARN', 't', 'recent')")
        .execute(&db)
        .await
        .unwrap();
    sqlx::query!(
        "INSERT INTO login_attempts (name, network, attempted_at) VALUES
        ('a', 'n', now() - interval '2 hours'), ('b', 'n', now())"
    )
    .execute(&db)
    .await
    .unwrap();
    let user = sqlx::query_scalar!(
        "INSERT INTO users (name, password_hash) VALUES ('u', 'x') RETURNING id"
    )
    .fetch_one(&db)
    .await
    .unwrap();
    sqlx::query!(
        "INSERT INTO sessions (token_hash, user_id, expires_at) VALUES
        ('\\x01', $1, now() - interval '1 day'), ('\\x02', $1, now() + interval '1 day')",
        user
    )
    .execute(&db)
    .await
    .unwrap();
    sqlx::query!(
        "INSERT INTO api_token (user_id, name, token_hash, read_only, expires_at) VALUES
        ($1, 'old', '\\x01', true, now() - interval '31 days'),
        ($1, 'just expired', '\\x02', true, now() - interval '1 day')",
        user
    )
    .execute(&db)
    .await
    .unwrap();

    let mut system = System::new(db.clone());
    for task in rustpal_system::built_in_tasks(&db) {
        system.add_task(task);
    }
    system.tick().await.unwrap();

    let log = sqlx::query_scalar!("SELECT message FROM log_entries")
        .fetch_all(&db)
        .await
        .unwrap();
    assert_eq!(log, ["recent"]);
    let attempts = sqlx::query_scalar!("SELECT name FROM login_attempts")
        .fetch_all(&db)
        .await
        .unwrap();
    assert_eq!(attempts, ["b"]);
    let sessions = sqlx::query_scalar!("SELECT count(*) FROM sessions")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(sessions, Some(1));
    let tokens = sqlx::query_scalar!("SELECT name FROM api_token")
        .fetch_all(&db)
        .await
        .unwrap();
    assert_eq!(tokens, ["just expired"]);
}
