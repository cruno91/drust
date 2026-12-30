#![allow(clippy::unwrap_used)]

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

use async_trait::async_trait;
use drust_cache::{Cache, Snapshot};
use drust_core::CacheMetadata;
use drust_extend::{
    Migration, Module, Modules, Stage, Update, UpdateContext, UpdateError, UpdateFn,
};
use drust_upgrade::{ConfigCheck, ConfigStage, Error, Options, Upgrade};
use sqlx::PgPool;

/// What happened, in order, across updates and the setup stage.
type Events = Arc<Mutex<Vec<String>>>;

const FORECASTS: Migration = Migration {
    id: "0001_forecasts",
    sql: "CREATE TABLE weather_forecasts (city text PRIMARY KEY);
          CREATE INDEX weather_forecasts_city ON weather_forecasts (city);",
};

/// Writes its name into the shared list, and fails while `fail` is set.
struct Note {
    name: &'static str,
    events: Events,
    fail: Arc<AtomicBool>,
}

#[async_trait]
impl UpdateFn for Note {
    async fn run(&self, ctx: UpdateContext) -> Result<(), UpdateError> {
        if self.fail.load(Ordering::SeqCst) {
            return Err(UpdateError::Failed(format!("{} failed", self.name)));
        }
        sqlx::query("INSERT INTO weather_forecasts (city) VALUES ($1) ON CONFLICT DO NOTHING")
            .bind(self.name)
            .execute(&ctx.db)
            .await?;
        self.events.lock().unwrap().push(self.name.into());
        Ok(())
    }
}

#[derive(Clone, Default)]
struct Weather {
    schema: Vec<Migration>,
    updates: Vec<(&'static str, Stage)>,
    events: Events,
    fail: Arc<AtomicBool>,
}

impl Weather {
    fn new() -> Self {
        Self {
            schema: vec![FORECASTS],
            ..Self::default()
        }
    }

    fn with_updates(mut self, updates: &[(&'static str, Stage)]) -> Self {
        self.updates = updates.to_vec();
        self
    }

    fn note(&self, name: &'static str) -> Note {
        Note {
            name,
            events: self.events.clone(),
            fail: self.fail.clone(),
        }
    }

    fn events(&self) -> Vec<String> {
        self.events.lock().unwrap().clone()
    }
}

impl Module for Weather {
    fn id(&self) -> &str {
        "weather"
    }
    fn label(&self) -> &str {
        "Weather"
    }
    fn schema(&self) -> Vec<Migration> {
        self.schema.clone()
    }
    fn updates(&self) -> Vec<Update> {
        self.updates
            .iter()
            .map(|(id, stage)| Update::new(id, "A test update", *stage, self.note(id)))
            .collect()
    }
    fn install(&self) -> Option<Arc<dyn UpdateFn>> {
        Some(Arc::new(self.note("install")))
    }
}

fn upgrade(db: &PgPool, modules: Vec<Arc<dyn Module>>) -> Upgrade {
    Upgrade::new(db.clone(), Modules::new(modules).unwrap(), "test")
}

fn weather(db: &PgPool, module: &Weather) -> Upgrade {
    upgrade(db, vec![Arc::new(module.clone())])
}

async fn run(upgrade: &Upgrade) -> drust_upgrade::Result<drust_upgrade::Report> {
    upgrade.run(Options::default()).await
}

async fn cities(db: &PgPool) -> Vec<String> {
    sqlx::query_scalar("SELECT city FROM weather_forecasts ORDER BY city")
        .fetch_all(db)
        .await
        .unwrap()
}

async fn outcomes(db: &PgPool) -> Vec<String> {
    sqlx::query_scalar("SELECT outcome FROM upgrades ORDER BY id")
        .fetch_all(db)
        .await
        .unwrap()
}

/// drust's migrations from before upgrades were tracked.
fn before_tracking() -> sqlx::migrate::Migrator {
    let mut migrator = sqlx::migrate::Migrator::DEFAULT;
    migrator.migrations = drust_db::MIGRATOR
        .iter()
        .filter(|migration| migration.version <= 30)
        .cloned()
        .collect();
    migrator
}

#[sqlx::test(migrations = false)]
async fn a_new_site_gets_every_table_and_installs_its_modules(db: PgPool) {
    let module = Weather::new().with_updates(&[("0001_fill", Stage::AfterSchema)]);
    let upgrade = weather(&db, &module);
    let report = run(&upgrade).await.unwrap();
    assert!(!report.plan.core.is_empty());
    assert_eq!(report.plan.install, ["weather"]);

    // The install code ran, and the update for older sites did not.
    assert_eq!(module.events(), ["install"]);
    assert_eq!(cities(&db).await, ["install"]);
    let state: String =
        sqlx::query_scalar("SELECT state FROM installed_modules WHERE id = 'weather'")
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(state, "installed");
    assert_eq!(outcomes(&db).await, ["done"]);

    // Again: nothing to do, and nothing recorded.
    let again = run(&upgrade).await.unwrap();
    assert!(again.plan.is_empty());
    assert!(!again.did_anything());
    assert_eq!(module.events(), ["install"]);
    assert_eq!(outcomes(&db).await, ["done"]);
}

#[sqlx::test(migrations = false)]
async fn a_site_from_before_tracking_keeps_its_modules_and_runs_their_updates(db: PgPool) {
    before_tracking().run(&db).await.unwrap();
    let module = Weather::new().with_updates(&[("0001_fill", Stage::AfterSchema)]);
    let report = run(&weather(&db, &module)).await.unwrap();
    assert_eq!(report.plan.core, ["0031 upgrades"]);
    assert_eq!(report.plan.record, ["weather"]);
    assert_eq!(
        module.events(),
        ["0001_fill"],
        "no install for a module that ran already"
    );
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn new_updates_run_once_in_stage_order(db: PgPool) {
    let module = Weather::new();
    run(&weather(&db, &module)).await.unwrap();

    let newer = Weather {
        events: Events::default(),
        ..module.clone()
    }
    .with_updates(&[
        ("0001_late", Stage::AfterConfig),
        ("0002_early", Stage::AfterSchema),
    ]);
    run(&weather(&db, &newer)).await.unwrap();
    assert_eq!(newer.events(), ["0002_early", "0001_late"]);

    run(&weather(&db, &newer)).await.unwrap();
    assert_eq!(newer.events().len(), 2, "each runs once");
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn a_failed_update_is_recorded_and_tried_again_next_time(db: PgPool) {
    let module = Weather::new();
    run(&weather(&db, &module)).await.unwrap();

    let newer = module
        .clone()
        .with_updates(&[("0001_fill", Stage::AfterSchema)]);
    newer.fail.store(true, Ordering::SeqCst);
    let error = run(&weather(&db, &newer)).await.unwrap_err();
    assert!(
        matches!(&error, Error::Failed { step, .. } if step == "weather update 0001_fill"),
        "{error}"
    );
    assert_eq!(outcomes(&db).await, ["done", "failed"]);

    newer.fail.store(false, Ordering::SeqCst);
    run(&weather(&db, &newer)).await.unwrap();
    assert_eq!(cities(&db).await, ["0001_fill", "install"]);
    assert_eq!(outcomes(&db).await, ["done", "failed", "done"]);
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn a_failed_install_is_tried_again_without_running_the_sql_twice(db: PgPool) {
    let module = Weather::new();
    module.fail.store(true, Ordering::SeqCst);
    assert!(run(&weather(&db, &module)).await.is_err());

    module.fail.store(false, Ordering::SeqCst);
    let report = run(&weather(&db, &module)).await.unwrap();
    assert_eq!(report.plan.install, ["weather"]);
    assert!(report.plan.schema.is_empty(), "the SQL ran the first time");
    assert_eq!(module.events(), ["install"]);
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn broken_sql_changes_nothing(db: PgPool) {
    let mut module = Weather::new();
    module.schema.push(Migration {
        id: "0002_broken",
        sql: "CREATE TABLE weather_cities (name text); CREATE TABLE nonsense (",
    });
    let error = run(&weather(&db, &module)).await.unwrap_err();
    assert!(
        error.to_string().contains("weather SQL 0002_broken"),
        "{error}"
    );
    let half: Option<String> = sqlx::query_scalar("SELECT to_regclass('weather_cities')::text")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(half, None, "each file runs in one transaction");
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn changed_sql_stops_the_upgrade(db: PgPool) {
    let mut module = Weather::new();
    run(&weather(&db, &module)).await.unwrap();
    module.schema[0].sql = "CREATE TABLE weather_forecasts (city text, day date)";
    let error = run(&weather(&db, &module)).await.unwrap_err();
    assert!(
        matches!(&error, Error::Refused(problems) if problems[0].contains("was changed")),
        "{error}"
    );
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn a_missing_module_stops_the_upgrade_until_it_is_forgotten(db: PgPool) {
    run(&weather(&db, &Weather::new())).await.unwrap();
    let without = upgrade(&db, vec![]);
    let error = run(&without).await.unwrap_err();
    assert!(error.to_string().contains("--forget weather"), "{error}");

    without
        .run(Options {
            forget: vec!["weather".into()],
            ..Options::default()
        })
        .await
        .unwrap();
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM applied_updates")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(left, 0);
    assert_eq!(cities(&db).await, ["install"], "its tables stay");
    assert!(without.plan(&[]).await.unwrap().is_empty());
}

/// Notes when it is asked, and has changes or problems as told.
struct Setup {
    events: Events,
    problems: Vec<String>,
}

#[async_trait]
impl ConfigStage for Setup {
    async fn compare(&self) -> Result<ConfigCheck, UpdateError> {
        self.events.lock().unwrap().push("compare".into());
        Ok(ConfigCheck {
            summary: "one view changes".into(),
            problems: self.problems.clone(),
            changes: true,
        })
    }
    async fn apply(&self) -> Result<(), UpdateError> {
        self.events.lock().unwrap().push("import".into());
        Ok(())
    }
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn the_setup_is_imported_between_the_two_stages(db: PgPool) {
    let module = Weather::new();
    run(&weather(&db, &module)).await.unwrap();
    let newer = Weather {
        events: Events::default(),
        ..module.clone()
    }
    .with_updates(&[
        ("0001_late", Stage::AfterConfig),
        ("0002_early", Stage::AfterSchema),
    ]);
    let setup = Setup {
        events: newer.events.clone(),
        problems: vec![],
    };
    let report = weather(&db, &newer)
        .run(Options {
            config: Some(&setup),
            ..Options::default()
        })
        .await
        .unwrap();
    let events = newer.events();
    let order: Vec<_> = events.iter().filter(|event| *event != "compare").collect();
    assert_eq!(order, ["0002_early", "import", "0001_late"]);
    assert_eq!(report.config.unwrap().summary, "one view changes");
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn problems_in_the_setup_stop_before_the_later_updates(db: PgPool) {
    let module = Weather::new();
    run(&weather(&db, &module)).await.unwrap();
    let newer = module
        .clone()
        .with_updates(&[("0001_late", Stage::AfterConfig)]);
    let setup = Setup {
        events: newer.events.clone(),
        problems: vec!["the view `x` has no display".into()],
    };
    let error = weather(&db, &newer)
        .run(Options {
            config: Some(&setup),
            ..Options::default()
        })
        .await
        .unwrap_err();
    assert!(
        matches!(&error, Error::Failed { step, .. } if step == "importing the setup"),
        "{error}"
    );
    assert!(!newer.events().contains(&"0001_late".to_owned()));
    assert!(!newer.events().contains(&"import".to_owned()));
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn an_upgrade_that_changes_something_empties_every_cache(db: PgPool) {
    let cache = Cache::new(db.clone(), 10);
    let fill = async || {
        let snapshot = Snapshot::take(&db).await.unwrap();
        cache.set(
            "page".into(),
            1,
            &CacheMetadata::default().with_tag("node:1"),
            snapshot,
        );
    };
    fill().await;
    run(&weather(&db, &Weather::new())).await.unwrap();
    assert_eq!(cache.get("page").await.unwrap(), None);

    // A server starting with nothing to do leaves them alone...
    fill().await;
    run(&weather(&db, &Weather::new())).await.unwrap();
    assert_eq!(cache.get("page").await.unwrap(), Some(1));

    // ...but `drust upgrade` always empties them.
    weather(&db, &Weather::new())
        .run(Options {
            always_clear_caches: true,
            ..Options::default()
        })
        .await
        .unwrap();
    assert_eq!(cache.get("page").await.unwrap(), None);
}

#[sqlx::test(migrations = false)]
async fn upgrades_at_the_same_time_do_the_work_once(db: PgPool) {
    let module = Weather::new();
    let (one, two) = (weather(&db, &module), weather(&db, &module));
    let (first, second) = tokio::join!(run(&one), run(&two));
    let did: Vec<bool> = [first.unwrap(), second.unwrap()]
        .iter()
        .map(drust_upgrade::Report::did_anything)
        .collect();
    assert!(did.contains(&true) && did.contains(&false), "{did:?}");
    assert_eq!(module.events(), ["install"]);
}
