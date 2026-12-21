#![allow(clippy::unwrap_used)]

use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use async_trait::async_trait;
use rustpal_core::Plugin;
use rustpal_system::{JobError, JobHandler, System, enqueue};
use serde_json::{Value, json};
use sqlx::PgPool;

struct Count {
    runs: Arc<AtomicUsize>,
    fail: bool,
}

impl Plugin for Count {
    fn id(&self) -> &str {
        "count"
    }
    fn label(&self) -> &str {
        "Count"
    }
}

#[async_trait]
impl JobHandler for Count {
    async fn run(&self, _: Value) -> Result<(), JobError> {
        self.runs.fetch_add(1, Ordering::SeqCst);
        // Long enough for a second runner to try to claim it.
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        if self.fail {
            Err(JobError::Failed("broken".into()))
        } else {
            Ok(())
        }
    }
}

fn system(db: &PgPool, runs: &Arc<AtomicUsize>, fail: bool) -> System {
    let mut system = System::new(db.clone());
    system
        .register_job(Arc::new(Count {
            runs: runs.clone(),
            fail,
        }))
        .unwrap();
    system
}

async fn add(db: &PgPool) -> i64 {
    let mut connection = db.acquire().await.unwrap();
    enqueue(&mut connection, "count", &json!({}), None)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_job_runs_once_and_is_deleted(db: PgPool) {
    let runs = Arc::new(AtomicUsize::new(0));
    let system = system(&db, &runs, false);
    add(&db).await;
    system.tick().await.unwrap();
    system.tick().await.unwrap();
    assert_eq!(runs.load(Ordering::SeqCst), 1);
    assert_eq!(rustpal_system::job_counts(&db).await.unwrap().waiting, 0);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_job_in_the_future_waits(db: PgPool) {
    let runs = Arc::new(AtomicUsize::new(0));
    let system = system(&db, &runs, false);
    let mut connection = db.acquire().await.unwrap();
    let later = Some(std::time::Duration::from_secs(3600));
    enqueue(&mut connection, "count", &json!({}), later)
        .await
        .unwrap();
    system.tick().await.unwrap();
    assert_eq!(runs.load(Ordering::SeqCst), 0);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_failing_job_is_retried_later_and_ends_up_failed(db: PgPool) {
    let runs = Arc::new(AtomicUsize::new(0));
    let system = system(&db, &runs, true);
    let id = add(&db).await;

    system.tick().await.unwrap();
    assert_eq!(runs.load(Ordering::SeqCst), 1);
    // The wait before the next try is not over, so nothing runs.
    system.tick().await.unwrap();
    assert_eq!(runs.load(Ordering::SeqCst), 1);
    let wait = sqlx::query_scalar!(
        r#"SELECT extract(epoch FROM run_at - now())::float8 AS "wait!: f64" FROM jobs WHERE id = $1"#,
        id
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert!((50.0..=60.0).contains(&wait), "{wait}");

    for tries in 2..=5 {
        sqlx::query!("UPDATE jobs SET run_at = now()")
            .execute(&db)
            .await
            .unwrap();
        system.tick().await.unwrap();
        assert_eq!(runs.load(Ordering::SeqCst), tries);
    }
    sqlx::query!("UPDATE jobs SET run_at = now()")
        .execute(&db)
        .await
        .unwrap();
    system.tick().await.unwrap();
    assert_eq!(runs.load(Ordering::SeqCst), 5, "no more tries");
    let counts = rustpal_system::job_counts(&db).await.unwrap();
    assert_eq!((counts.waiting, counts.failed), (0, 1));
    let failed = rustpal_system::failed_jobs(&db).await.unwrap();
    assert_eq!(failed[0].last_error.as_deref(), Some("broken"));

    // Retrying gives it new attempts.
    assert!(rustpal_system::retry(&db, id).await.unwrap());
    system.tick().await.unwrap();
    assert_eq!(runs.load(Ordering::SeqCst), 6);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn failed_jobs_can_be_deleted_but_waiting_ones_cannot(db: PgPool) {
    let waiting = add(&db).await;
    assert!(!rustpal_system::delete_failed(&db, waiting).await.unwrap());
    sqlx::query!("UPDATE jobs SET attempts = max_attempts")
        .execute(&db)
        .await
        .unwrap();
    assert!(rustpal_system::delete_failed(&db, waiting).await.unwrap());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_job_of_an_unknown_kind_fails(db: PgPool) {
    let system = System::new(db.clone());
    add(&db).await;
    system.tick().await.unwrap();
    let error = sqlx::query_scalar!("SELECT last_error FROM jobs")
        .fetch_one(&db)
        .await
        .unwrap();
    assert!(error.unwrap().contains("no handler"));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn runners_at_the_same_time_never_run_a_job_twice(db: PgPool) {
    let runs = Arc::new(AtomicUsize::new(0));
    for _ in 0..20 {
        add(&db).await;
    }
    let mut tasks = Vec::new();
    for _ in 0..4 {
        let system = system(&db, &runs, false);
        tasks.push(tokio::spawn(async move { system.tick().await.unwrap() }));
    }
    for task in tasks {
        task.await.unwrap();
    }
    assert_eq!(runs.load(Ordering::SeqCst), 20);
    assert_eq!(rustpal_system::job_counts(&db).await.unwrap().waiting, 0);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_job_saved_in_a_transaction_that_rolls_back_never_runs(db: PgPool) {
    let runs = Arc::new(AtomicUsize::new(0));
    let system = system(&db, &runs, false);
    let mut transaction = db.begin().await.unwrap();
    enqueue(&mut transaction, "count", &json!({}), None)
        .await
        .unwrap();
    transaction.rollback().await.unwrap();
    system.tick().await.unwrap();
    assert_eq!(runs.load(Ordering::SeqCst), 0);
}

struct Hang;

impl Plugin for Hang {
    fn id(&self) -> &str {
        "hang"
    }
    fn label(&self) -> &str {
        "Hang"
    }
}

#[async_trait]
impl JobHandler for Hang {
    async fn run(&self, _: Value) -> Result<(), JobError> {
        std::future::pending().await
    }
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_job_that_never_finishes_fails_and_does_not_block_others(db: PgPool) {
    let runs = Arc::new(AtomicUsize::new(0));
    let mut system =
        system(&db, &runs, false).with_job_limit(std::time::Duration::from_millis(200));
    system.register_job(Arc::new(Hang)).unwrap();
    let mut connection = db.acquire().await.unwrap();
    enqueue(&mut connection, "hang", &json!({}), None)
        .await
        .unwrap();
    add(&db).await;
    system.tick().await.unwrap();
    assert_eq!(runs.load(Ordering::SeqCst), 1, "the other job still ran");
    let error = sqlx::query_scalar!("SELECT last_error FROM jobs")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(error.as_deref(), Some("the job took too long"));
}

/// Acts like another server that claims the job while this one still runs it.
struct Taken(PgPool);

impl Plugin for Taken {
    fn id(&self) -> &str {
        "taken"
    }
    fn label(&self) -> &str {
        "Taken"
    }
}

#[async_trait]
impl JobHandler for Taken {
    async fn run(&self, _: Value) -> Result<(), JobError> {
        sqlx::query!("UPDATE jobs SET attempts = attempts + 1, last_error = 'second try'")
            .execute(&self.0)
            .await
            .unwrap();
        Ok(())
    }
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_job_that_is_claimed_again_is_not_changed_by_the_older_try(db: PgPool) {
    let mut system = System::new(db.clone());
    system.register_job(Arc::new(Taken(db.clone()))).unwrap();
    let mut connection = db.acquire().await.unwrap();
    enqueue(&mut connection, "taken", &json!({}), None)
        .await
        .unwrap();
    system.tick().await.unwrap();
    // The first try succeeded, but it no longer owns the job, so it must not
    // delete it.
    let error = sqlx::query_scalar!("SELECT last_error FROM jobs")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(error.as_deref(), Some("second try"));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_job_that_is_still_running_is_not_listed_as_failed(db: PgPool) {
    let id = add(&db).await;
    sqlx::query!(
        "UPDATE jobs SET attempts = max_attempts, locked_until = now() + interval '1 minute'"
    )
    .execute(&db)
    .await
    .unwrap();
    assert!(rustpal_system::failed_jobs(&db).await.unwrap().is_empty());
    assert_eq!(rustpal_system::job_counts(&db).await.unwrap().failed, 0);
    assert!(!rustpal_system::retry(&db, id).await.unwrap());
    assert!(!rustpal_system::delete_failed(&db, id).await.unwrap());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn the_runner_stops_when_signalled_even_with_jobs_waiting(db: PgPool) {
    let runs = Arc::new(AtomicUsize::new(0));
    for _ in 0..50 {
        add(&db).await;
    }
    let (stop, stopped) = tokio::sync::watch::channel(false);
    let running = tokio::spawn(system(&db, &runs, false).run(stopped));
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    stop.send_replace(true);
    tokio::time::timeout(std::time::Duration::from_secs(5), running)
        .await
        .unwrap()
        .unwrap();
    assert!(runs.load(Ordering::SeqCst) < 50, "stopped between jobs");
}
