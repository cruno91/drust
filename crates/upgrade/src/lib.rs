//! `drust upgrade`: brings a site's database in line with its program, after
//! drust or a module changed.
//!
//! In order: drust's own migrations, the SQL of every module, installing new
//! modules, the Rust updates of modules, importing the setup, the updates that
//! need the setup, and emptying every cache. See `docs/plans/upgrades.md`.

mod plan;
mod state;

use std::time::{Duration, Instant};

use async_trait::async_trait;
use drust_extend::{Modules, Stage, UpdateContext, UpdateError};
use drust_system::{CheckResult, Severity, StatusCheck};
use serde::Serialize;
use sqlx::PgPool;

use plan::{CoreMigration, ModuleCode, checksum};
pub use plan::{Plan, PlannedStep, PlannedUpdate};
use state::{Kind, State};

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("database query failed")]
    Database(#[from] sqlx::Error),
    #[error(transparent)]
    Migrate(#[from] drust_db::Error),
    #[error("nothing was upgraded:\n{}", .0.join("\n"))]
    Refused(Vec<String>),
    #[error("the upgrade stopped at {step}")]
    Failed {
        step: String,
        #[source]
        source: UpdateError,
    },
}

/// Importing the setup from files, which the program supplies, since it knows
/// how to build everything the import needs.
#[async_trait]
pub trait ConfigStage: Send + Sync {
    /// What importing would change, without changing anything.
    async fn compare(&self) -> Result<ConfigCheck, UpdateError>;
    /// Makes the site match the files. Only called after `compare` found
    /// changes and no problems.
    async fn apply(&self) -> Result<(), UpdateError>;
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct ConfigCheck {
    /// What would change, to show people.
    pub summary: String,
    pub problems: Vec<String>,
    pub changes: bool,
}

#[derive(Default)]
pub struct Options<'a> {
    /// Imported between the two stages of updates, when given.
    pub config: Option<&'a dyn ConfigStage>,
    /// Missing modules whose records are removed.
    pub forget: Vec<String>,
    /// Empties every cache even when there was nothing to do, as `drust
    /// upgrade` does. A server that starts only empties them after changes.
    pub always_clear_caches: bool,
}

/// One step that ran, and how long it took.
#[derive(Debug, Clone, Serialize)]
pub struct StepRecord {
    pub step: String,
    pub millis: u64,
}

/// What an upgrade did.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Report {
    pub plan: Plan,
    pub config: Option<ConfigCheck>,
    pub steps: Vec<StepRecord>,
}

impl Report {
    pub fn did_anything(&self) -> bool {
        !self.steps.is_empty()
    }
}

/// A key for `pg_advisory_lock` that nothing else uses: "drustupg".
const LOCK: i64 = 0x6472_7573_7475_7067;

#[derive(Clone)]
pub struct Upgrade {
    db: PgPool,
    modules: Modules,
    version: String,
}

impl Upgrade {
    /// `version` is the program's, for the history in `upgrades`.
    pub fn new(db: PgPool, modules: Modules, version: impl Into<String>) -> Self {
        Self {
            db,
            modules,
            version: version.into(),
        }
    }

    /// What an upgrade would do now. Changes nothing, and takes no lock.
    pub async fn plan(&self, forget: &[String]) -> Result<Plan> {
        let state = State::read(&mut *self.db.acquire().await?).await?;
        Ok(plan::plan(
            &CoreMigration::all(),
            &ModuleCode::all(&self.modules),
            &state,
            forget,
        ))
    }

    /// Upgrades the site. Only one upgrade runs at a time on a database: the
    /// others wait, then find less to do.
    pub async fn run(&self, options: Options<'_>) -> Result<Report> {
        let mut lock = self.db.acquire().await?;
        // Closing the connection releases the lock, whatever happens.
        lock.close_on_drop();
        let free: bool = sqlx::query_scalar!(r#"SELECT pg_try_advisory_lock($1) AS "free!""#, LOCK)
            .fetch_one(&mut *lock)
            .await?;
        if !free {
            tracing::info!("waiting for another upgrade of this database to finish");
            sqlx::query!("SELECT pg_advisory_lock($1)", LOCK)
                .execute(&mut *lock)
                .await?;
        }
        let result = self.run_locked(&options).await;
        drop(lock.close().await);
        result
    }

    async fn run_locked(&self, options: &Options<'_>) -> Result<Report> {
        let mut report = Report {
            plan: self.plan(&options.forget).await?,
            ..Report::default()
        };
        if !report.plan.problems.is_empty() {
            return Err(Error::Refused(report.plan.problems));
        }
        let config = match options.config {
            // Compared now only if the tables stay the same; otherwise after.
            Some(stage) if !report.plan.changes_schema() => {
                Some(stage.compare().await.map_err(|source| Error::Failed {
                    step: "comparing the setup".into(),
                    source,
                })?)
            }
            _ => None,
        };
        let nothing_to_do = report.plan.is_empty()
            && config
                .as_ref()
                .is_none_or(|config| !config.changes && config.problems.is_empty());
        if nothing_to_do && !options.always_clear_caches {
            report.config = config;
            return Ok(report);
        }

        if !report.plan.core.is_empty() {
            let started = Instant::now();
            drust_db::migrate(&self.db).await?;
            report.steps.push(record("drust migrations", started));
        }
        let id = sqlx::query_scalar!(
            "INSERT INTO upgrades (drust_version) VALUES ($1) RETURNING id",
            self.version
        )
        .fetch_one(&self.db)
        .await?;

        let result = self.steps(options, &mut report).await;
        let (outcome, failed_at) = match &result {
            Ok(()) => ("done", None),
            Err(error) => ("failed", Some(error.to_string())),
        };
        let mut steps = serde_json::to_value(&report.steps).unwrap_or_default();
        if let (Some(error), Some(list)) = (failed_at, steps.as_array_mut()) {
            list.push(serde_json::json!({ "failed": error }));
        }
        sqlx::query!(
            "UPDATE upgrades SET finished_at = now(), outcome = $2, steps = $3 WHERE id = $1",
            id,
            outcome,
            steps
        )
        .execute(&self.db)
        .await?;
        result?;
        tracing::info!(target: "audit", version = self.version, "site upgraded");
        Ok(report)
    }

    async fn steps(&self, options: &Options<'_>, report: &mut Report) -> Result<()> {
        let plan = report.plan.clone();
        let code = ModuleCode::all(&self.modules);
        let ctx = UpdateContext {
            db: self.db.clone(),
            modules: self.modules.clone(),
        };

        if !plan.forget.is_empty() {
            let started = Instant::now();
            sqlx::query!(
                "DELETE FROM installed_modules WHERE id = ANY($1)",
                &plan.forget
            )
            .execute(&self.db)
            .await?;
            report
                .steps
                .push(record("forgetting missing modules", started));
        }
        let mark = |ids: Vec<String>, state: &'static str| {
            sqlx::query!(
                "INSERT INTO installed_modules (id, state) SELECT unnest($1::text[]), $2
                ON CONFLICT (id) DO NOTHING",
                &ids,
                state
            )
            .execute(&self.db)
        };
        if !plan.record.is_empty() {
            let started = Instant::now();
            mark(plan.record.clone(), "installed").await?;
            report.steps.push(record("recording the modules", started));
        }
        if !plan.install.is_empty() {
            mark(plan.install.clone(), "installing").await?;
        }

        for step in &plan.schema {
            let started = Instant::now();
            let migration = code
                .iter()
                .find(|module| module.id == step.module)
                .and_then(|module| module.schema.iter().find(|m| m.id == step.id));
            let Some(migration) = migration else {
                continue;
            };
            let name = format!("{} SQL {}", step.module, step.id);
            let mut tx = self.db.begin().await?;
            sqlx::raw_sql(migration.sql)
                .execute(&mut *tx)
                .await
                .map_err(|error| failed(&name, error.into()))?;
            applied(
                &mut tx,
                &step.module,
                Kind::Schema,
                &step.id,
                Some(checksum(migration.sql)),
                started,
            )
            .await?;
            tx.commit().await?;
            report.steps.push(record(&name, started));
        }

        for id in &plan.install {
            let started = Instant::now();
            let name = format!("installing {id}");
            let Some(module) = code.iter().find(|module| &module.id == id) else {
                continue;
            };
            if let Some(install) = &module.install {
                install
                    .run(ctx.clone())
                    .await
                    .map_err(|error| failed(&name, error))?;
            }
            let mut tx = self.db.begin().await?;
            for skipped in plan.skipped.iter().filter(|step| &step.module == id) {
                applied(&mut tx, id, Kind::Update, &skipped.id, None, started).await?;
            }
            sqlx::query!(
                "UPDATE installed_modules SET state = 'installed', installed_at = now() WHERE id = $1",
                id
            )
            .execute(&mut *tx)
            .await?;
            tx.commit().await?;
            report.steps.push(record(&name, started));
        }

        self.updates(&code, &plan, Stage::AfterSchema, &ctx, report)
            .await?;

        if let Some(stage) = options.config {
            let started = Instant::now();
            let check = stage
                .compare()
                .await
                .map_err(|error| failed("comparing the setup", error))?;
            if !check.problems.is_empty() {
                let problems = check.problems.join("\n");
                report.config = Some(check);
                return Err(failed(
                    "importing the setup",
                    UpdateError::Failed(format!("the setup files have problems:\n{problems}")),
                ));
            }
            if check.changes {
                stage
                    .apply()
                    .await
                    .map_err(|error| failed("importing the setup", error))?;
                report.steps.push(record("importing the setup", started));
            }
            report.config = Some(check);
        }

        self.updates(&code, &plan, Stage::AfterConfig, &ctx, report)
            .await?;

        if report.did_anything() || options.always_clear_caches {
            let started = Instant::now();
            drust_cache::invalidate_all(&mut *self.db.acquire().await?).await?;
            report.steps.push(record("emptying the caches", started));
        }
        Ok(())
    }

    async fn updates(
        &self,
        code: &[ModuleCode],
        plan: &Plan,
        stage: Stage,
        ctx: &UpdateContext,
        report: &mut Report,
    ) -> Result<()> {
        for planned in plan.updates_at(stage) {
            let started = Instant::now();
            let name = format!("{} update {}", planned.module, planned.id);
            let update = code
                .iter()
                .find(|module| module.id == planned.module)
                .and_then(|module| module.updates.iter().find(|u| u.id == planned.id));
            let Some(update) = update else {
                continue;
            };
            update
                .run
                .run(ctx.clone())
                .await
                .map_err(|error| failed(&name, error))?;
            let mut tx = self.db.begin().await?;
            applied(
                &mut tx,
                &planned.module,
                Kind::Update,
                &planned.id,
                None,
                started,
            )
            .await?;
            tx.commit().await?;
            report.steps.push(record(&name, started));
        }
        Ok(())
    }
}

fn failed(step: &str, source: UpdateError) -> Error {
    Error::Failed {
        step: step.to_owned(),
        source,
    }
}

fn record(step: &str, started: Instant) -> StepRecord {
    StepRecord {
        step: step.to_owned(),
        millis: millis(started.elapsed()),
    }
}

fn millis(elapsed: Duration) -> u64 {
    u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
}

async fn applied(
    tx: &mut sqlx::PgConnection,
    module: &str,
    kind: Kind,
    id: &str,
    checksum: Option<Vec<u8>>,
    started: Instant,
) -> sqlx::Result<()> {
    let duration = i32::try_from(started.elapsed().as_millis()).unwrap_or(i32::MAX);
    sqlx::query!(
        "INSERT INTO applied_updates (module, kind, id, checksum, duration_ms)
        VALUES ($1, $2, $3, $4, $5)",
        module,
        kind.as_str(),
        id,
        checksum,
        duration
    )
    .execute(tx)
    .await?;
    Ok(())
}

/// A line on the status page that is a problem while an upgrade is pending.
pub struct PendingCheck(Upgrade);

impl PendingCheck {
    pub fn new(upgrade: Upgrade) -> Self {
        Self(upgrade)
    }
}

#[async_trait]
impl StatusCheck for PendingCheck {
    async fn check(&self) -> Vec<CheckResult> {
        const TITLE: &str = "Database updates";
        let result = match self.0.plan(&[]).await {
            Ok(plan) if !plan.problems.is_empty() => CheckResult::new(
                TITLE,
                Severity::Problem,
                format!(
                    "The database cannot be upgraded: {}",
                    plan.problems.join(" ")
                ),
            ),
            Ok(plan) if !plan.is_empty() => CheckResult::new(
                TITLE,
                Severity::Problem,
                "Some updates have not run. Run drust upgrade.",
            ),
            Ok(_) => CheckResult::new(TITLE, Severity::Fine, "Up to date."),
            Err(error) => CheckResult::new(
                TITLE,
                Severity::Warning,
                format!("Could not be checked: {}", drust_system::describe(&error)),
            ),
        };
        vec![result]
    }
}
