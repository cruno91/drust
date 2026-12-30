//! What an upgrade will do, worked out from the program and the database
//! without changing either.

use std::{
    collections::BTreeSet,
    fmt::{self, Display},
    sync::Arc,
};

use drust_extend::{Migration, Modules, Stage, Update, UpdateFn, is_valid_update_id};
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::state::{Kind, ModuleState, State};

/// A drust migration, as the program has it.
#[derive(Debug, Clone)]
pub(crate) struct CoreMigration {
    pub version: i64,
    pub description: String,
    pub checksum: Vec<u8>,
}

impl CoreMigration {
    pub fn all() -> Vec<Self> {
        drust_db::MIGRATOR
            .iter()
            .filter(|migration| !migration.migration_type.is_down_migration())
            .map(|migration| Self {
                version: migration.version,
                description: migration.description.to_string(),
                checksum: migration.checksum.to_vec(),
            })
            .collect()
    }
}

/// What a module gives the upgrade, collected once.
#[derive(Clone)]
pub(crate) struct ModuleCode {
    pub id: String,
    pub schema: Vec<Migration>,
    pub updates: Vec<Update>,
    pub install: Option<Arc<dyn UpdateFn>>,
}

impl ModuleCode {
    pub fn all(modules: &Modules) -> Vec<Self> {
        modules
            .iter()
            .map(|module| {
                let mut schema = module.schema();
                schema.sort_by_key(|migration| migration.id);
                let mut updates = module.updates();
                updates.sort_by_key(|update| update.id);
                Self {
                    id: module.id().to_owned(),
                    schema,
                    updates,
                    install: module.install(),
                }
            })
            .collect()
    }
}

pub(crate) fn checksum(sql: &str) -> Vec<u8> {
    Sha256::digest(sql.as_bytes()).to_vec()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PlannedStep {
    pub module: String,
    pub id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PlannedUpdate {
    pub module: String,
    pub id: String,
    pub description: String,
    pub stage: Stage,
}

/// What an upgrade will do, in order, or why it will not start.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Plan {
    /// drust's own migrations, as `0031 upgrades`.
    pub core: Vec<String>,
    /// Missing modules whose records are removed, because `--forget` named them.
    pub forget: Vec<String>,
    /// Modules that ran before upgrades were tracked, recorded as installed
    /// without their install code.
    pub record: Vec<String>,
    /// Modules that are new to the site.
    pub install: Vec<String>,
    pub schema: Vec<PlannedStep>,
    /// Updates of new modules, recorded as done without running.
    pub skipped: Vec<PlannedStep>,
    /// In the order they run: every `AfterSchema` update, then every
    /// `AfterConfig` one.
    pub updates: Vec<PlannedUpdate>,
    /// Reasons not to start. Nothing is done while there are any.
    pub problems: Vec<String>,
}

impl Plan {
    /// Whether the database is up to date with the program. The setup files
    /// are not part of this.
    pub fn is_empty(&self) -> bool {
        self.core.is_empty()
            && self.forget.is_empty()
            && self.record.is_empty()
            && self.install.is_empty()
            && self.schema.is_empty()
            && self.updates.is_empty()
    }

    /// Whether anything changes the tables, in which case the setup cannot be
    /// compared with the files until it has run.
    pub fn changes_schema(&self) -> bool {
        !self.core.is_empty() || !self.schema.is_empty()
    }

    pub fn updates_at(&self, stage: Stage) -> impl Iterator<Item = &PlannedUpdate> {
        self.updates
            .iter()
            .filter(move |update| update.stage == stage)
    }
}

impl Display for Plan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_empty() && self.problems.is_empty() {
            return writeln!(f, "The database is up to date.");
        }
        let list = |f: &mut fmt::Formatter<'_>, title: &str, items: &[String]| {
            if items.is_empty() {
                return Ok(());
            }
            writeln!(f, "{title}:")?;
            items.iter().try_for_each(|item| writeln!(f, "  {item}"))
        };
        let steps = |steps: &[PlannedStep]| -> Vec<String> {
            steps
                .iter()
                .map(|step| format!("{} {}", step.module, step.id))
                .collect()
        };
        let updates = |stage| -> Vec<String> {
            self.updates_at(stage)
                .map(|update| format!("{} {}: {}", update.module, update.id, update.description))
                .collect()
        };
        list(f, "drust migrations", &self.core)?;
        list(
            f,
            "Forget these missing modules (their tables stay)",
            &self.forget,
        )?;
        list(f, "Record as installed", &self.record)?;
        list(f, "Install", &self.install)?;
        list(f, "Module SQL", &steps(&self.schema))?;
        list(
            f,
            "Updates to record as done, for new modules",
            &steps(&self.skipped),
        )?;
        list(f, "Updates", &updates(Stage::AfterSchema))?;
        list(
            f,
            "Updates after the setup is imported",
            &updates(Stage::AfterConfig),
        )?;
        list(f, "Problems, so nothing will be done", &self.problems)
    }
}

/// Works out the plan. `forget` names the missing modules to forget.
pub(crate) fn plan(
    core: &[CoreMigration],
    code: &[ModuleCode],
    state: &State,
    forget: &[String],
) -> Plan {
    let mut plan = Plan::default();
    plan_core(core, state, &mut plan);

    let in_program: BTreeSet<&str> = code.iter().map(|module| module.id.as_str()).collect();
    for id in forget {
        if in_program.contains(id.as_str()) {
            plan.problems.push(format!(
                "the module `{id}` is in the program, so it cannot be forgotten"
            ));
        } else if !state.modules.contains_key(id) {
            plan.problems
                .push(format!("no module called `{id}` is installed"));
        } else {
            plan.forget.push(id.clone());
        }
    }
    for id in state.modules.keys() {
        if !in_program.contains(id.as_str()) && !forget.contains(id) {
            plan.problems.push(format!(
                "the module `{id}` is installed but is not in the program: put it back, or run \
                 `drust upgrade --forget {id}` to forget it and leave its tables"
            ));
        }
    }

    for module in code {
        plan_module(module, state, &mut plan);
    }
    // Stable, so that each stage keeps the order of the modules and their IDs.
    plan.updates.sort_by_key(|update| update.stage);
    plan
}

fn plan_core(core: &[CoreMigration], state: &State, plan: &mut Plan) {
    let applied = state.core.as_deref().unwrap_or_default();
    for row in applied {
        match core
            .iter()
            .find(|migration| migration.version == row.version)
        {
            None => plan.problems.push(format!(
                "the database has drust migration {} that this program does not know, so it \
                 was upgraded by a newer drust: restore the backup from before that upgrade",
                row.version
            )),
            Some(_) if !row.success => plan.problems.push(format!(
                "drust migration {} stopped part-way: restore the backup from before the upgrade",
                row.version
            )),
            Some(migration) if migration.checksum != row.checksum => {
                plan.problems.push(format!(
                    "drust migration {} was changed after it ran on this database",
                    row.version
                ));
            }
            Some(_) => {}
        }
    }
    plan.core = core
        .iter()
        .filter(|migration| !applied.iter().any(|row| row.version == migration.version))
        .map(|migration| format!("{:04} {}", migration.version, migration.description))
        .collect();
}

/// How a module stands before the upgrade.
enum Standing {
    New,
    /// Ran before upgrades were tracked.
    Untracked,
    Installed,
}

fn plan_module(module: &ModuleCode, state: &State, plan: &mut Plan) {
    let id = &module.id;
    if !check_ids(module, plan) {
        return;
    }
    let standing = if state.is_new_site() {
        Standing::New
    } else if !state.tracked {
        Standing::Untracked
    } else {
        match state.modules.get(id) {
            Some(ModuleState::Installed) => Standing::Installed,
            Some(ModuleState::Installing) | None => Standing::New,
        }
    };
    match standing {
        Standing::New => plan.install.push(id.clone()),
        Standing::Untracked => plan.record.push(id.clone()),
        Standing::Installed => {}
    }

    let applied = state.applied_ids(id, Kind::Schema);
    for unknown in applied
        .iter()
        .filter(|applied| !module.schema.iter().any(|m| m.id == **applied))
    {
        plan.problems.push(format!(
            "the module `{id}` has no SQL file `{unknown}`, which ran on this database: it was \
             removed, or a newer version of the module ran here"
        ));
    }
    for migration in &module.schema {
        let key = (id.clone(), Kind::Schema, migration.id.to_owned());
        match state.applied.get(&key) {
            None => plan.schema.push(PlannedStep {
                module: id.clone(),
                id: migration.id.to_owned(),
            }),
            Some(stored) if stored.as_deref() != Some(&checksum(migration.sql)[..]) => {
                plan.problems.push(format!(
                    "the SQL file `{}` of the module `{id}` was changed after it ran on this \
                     database: add a new file instead",
                    migration.id
                ));
            }
            Some(_) => {}
        }
    }

    let applied = state.applied_ids(id, Kind::Update);
    // Old updates may be removed once every site has run them, but one that
    // sorts after all of the program's means newer code ran here.
    let last = module.updates.last().map(|update| update.id);
    for unknown in applied
        .iter()
        .filter(|applied| last.is_none_or(|last| **applied > last))
    {
        plan.problems.push(format!(
            "the module `{id}` has no update `{unknown}`, which ran on this database, so a newer \
             version of the module ran here"
        ));
    }
    for update in module
        .updates
        .iter()
        .filter(|update| !applied.contains(update.id))
    {
        if matches!(standing, Standing::New) {
            plan.skipped.push(PlannedStep {
                module: id.clone(),
                id: update.id.to_owned(),
            });
        } else {
            plan.updates.push(PlannedUpdate {
                module: id.clone(),
                id: update.id.to_owned(),
                description: update.description.to_owned(),
                stage: update.stage,
            });
        }
    }
}

/// Adds a problem for each bad or repeated ID. Returns whether all are good.
fn check_ids(module: &ModuleCode, plan: &mut Plan) -> bool {
    let before = plan.problems.len();
    let mut check = |what: &str, ids: Vec<&str>| {
        let mut seen = BTreeSet::new();
        for id in ids {
            if !is_valid_update_id(id) {
                plan.problems.push(format!(
                    "the {what} `{id}` of the module `{}` must be lower case letters, digits and \
                     underscores",
                    module.id
                ));
            } else if !seen.insert(id) {
                plan.problems.push(format!(
                    "the module `{}` has two {what}s called `{id}`",
                    module.id
                ));
            }
        }
    };
    check("SQL file", module.schema.iter().map(|m| m.id).collect());
    check("update", module.updates.iter().map(|u| u.id).collect());
    plan.problems.len() == before
}

#[cfg(test)]
mod tests {
    use drust_extend::{UpdateContext, UpdateError};

    use super::*;
    use crate::state::AppliedCore;

    async fn nothing(_: UpdateContext) -> Result<(), UpdateError> {
        Ok(())
    }

    fn core() -> Vec<CoreMigration> {
        (1..=2)
            .map(|version| CoreMigration {
                version,
                description: format!("m{version}"),
                checksum: vec![version as u8],
            })
            .collect()
    }

    fn applied_core(versions: &[i64]) -> Option<Vec<AppliedCore>> {
        Some(
            versions
                .iter()
                .map(|&version| AppliedCore {
                    version,
                    success: true,
                    checksum: vec![version as u8],
                })
                .collect(),
        )
    }

    fn weather() -> ModuleCode {
        ModuleCode {
            id: "weather".into(),
            schema: vec![
                Migration {
                    id: "0001_forecasts",
                    sql: "CREATE TABLE weather_forecasts ()",
                },
                Migration {
                    id: "0002_cities",
                    sql: "CREATE TABLE weather_cities ()",
                },
            ],
            updates: vec![
                Update::new("0001_late", "Late", Stage::AfterConfig, nothing),
                Update::new("0002_fill", "Fill", Stage::AfterSchema, nothing),
            ],
            install: None,
        }
    }

    fn tracked(modules: &[(&str, ModuleState)]) -> State {
        State {
            core: applied_core(&[1, 2]),
            tracked: true,
            modules: modules
                .iter()
                .map(|(id, state)| ((*id).to_owned(), *state))
                .collect(),
            applied: Default::default(),
        }
    }

    fn apply(state: &mut State, module: &str, kind: Kind, id: &str, sql: Option<&str>) {
        state
            .applied
            .insert((module.into(), kind, id.into()), sql.map(checksum));
    }

    #[test]
    fn a_new_site_installs_every_module_and_skips_their_updates() {
        let plan = plan(&core(), &[weather()], &State::default(), &[]);
        assert_eq!(plan.core, ["0001 m1", "0002 m2"]);
        assert_eq!(plan.install, ["weather"]);
        assert_eq!(plan.schema.len(), 2);
        assert_eq!(plan.skipped.len(), 2);
        assert!(plan.updates.is_empty());
        assert!(plan.problems.is_empty());
    }

    #[test]
    fn a_site_from_before_tracking_records_its_modules_and_runs_their_updates() {
        let state = State {
            core: applied_core(&[1]),
            ..State::default()
        };
        let plan = plan(&core(), &[weather()], &state, &[]);
        assert_eq!(plan.core, ["0002 m2"]);
        assert_eq!(plan.record, ["weather"]);
        assert!(plan.install.is_empty());
        // Each stage in turn, whatever the order of the IDs.
        let order: Vec<_> = plan.updates.iter().map(|u| u.id.as_str()).collect();
        assert_eq!(order, ["0002_fill", "0001_late"]);
    }

    #[test]
    fn an_installed_module_runs_only_what_is_new() {
        let mut state = tracked(&[("weather", ModuleState::Installed)]);
        apply(
            &mut state,
            "weather",
            Kind::Schema,
            "0001_forecasts",
            Some("CREATE TABLE weather_forecasts ()"),
        );
        apply(&mut state, "weather", Kind::Update, "0001_late", None);
        let plan = plan(&core(), &[weather()], &state, &[]);
        assert!(plan.core.is_empty() && plan.install.is_empty());
        assert_eq!(
            plan.schema,
            [PlannedStep {
                module: "weather".into(),
                id: "0002_cities".into()
            }]
        );
        assert_eq!(plan.updates.len(), 1);
        assert_eq!(plan.updates[0].id, "0002_fill");
    }

    #[test]
    fn a_module_that_stopped_installing_is_installed_again() {
        let mut state = tracked(&[("weather", ModuleState::Installing)]);
        apply(
            &mut state,
            "weather",
            Kind::Schema,
            "0001_forecasts",
            Some("CREATE TABLE weather_forecasts ()"),
        );
        let plan = plan(&core(), &[weather()], &state, &[]);
        assert_eq!(plan.install, ["weather"]);
        assert_eq!(plan.schema.len(), 1);
        assert_eq!(plan.skipped.len(), 2);
    }

    #[test]
    fn up_to_date_is_empty() {
        let mut state = tracked(&[("weather", ModuleState::Installed)]);
        for (id, sql) in [
            ("0001_forecasts", "CREATE TABLE weather_forecasts ()"),
            ("0002_cities", "CREATE TABLE weather_cities ()"),
        ] {
            apply(&mut state, "weather", Kind::Schema, id, Some(sql));
        }
        apply(&mut state, "weather", Kind::Update, "0001_late", None);
        apply(&mut state, "weather", Kind::Update, "0002_fill", None);
        let plan = plan(&core(), &[weather()], &state, &[]);
        assert!(plan.is_empty(), "{plan}");
        assert!(plan.problems.is_empty());
        assert_eq!(plan.to_string(), "The database is up to date.\n");
    }

    #[test]
    fn changed_sql_is_refused() {
        let mut state = tracked(&[("weather", ModuleState::Installed)]);
        apply(
            &mut state,
            "weather",
            Kind::Schema,
            "0001_forecasts",
            Some("CREATE TABLE other ()"),
        );
        let plan = plan(&core(), &[weather()], &state, &[]);
        assert!(
            plan.problems[0].contains("was changed after it ran"),
            "{:?}",
            plan.problems
        );
    }

    #[test]
    fn work_done_by_newer_code_is_refused() {
        let mut state = tracked(&[("weather", ModuleState::Installed)]);
        state.core = applied_core(&[1, 2, 3]);
        apply(&mut state, "weather", Kind::Schema, "0003_new", Some("x"));
        apply(&mut state, "weather", Kind::Update, "0009_new", None);
        let plan = plan(&core(), &[weather()], &state, &[]);
        assert_eq!(plan.problems.len(), 3, "{:?}", plan.problems);
        assert!(plan.problems[0].contains("drust migration 3"));
    }

    #[test]
    fn old_updates_may_be_removed_from_the_code() {
        let mut state = tracked(&[("weather", ModuleState::Installed)]);
        apply(&mut state, "weather", Kind::Update, "0000_ancient", None);
        let plan = plan(&core(), &[weather()], &state, &[]);
        assert!(plan.problems.is_empty(), "{:?}", plan.problems);
    }

    #[test]
    fn a_changed_or_failed_drust_migration_is_refused() {
        let mut state = tracked(&[]);
        if let Some(core) = state.core.as_mut() {
            core[0].checksum = vec![9];
            core[1].success = false;
        }
        let plan = plan(&core(), &[], &state, &[]);
        assert_eq!(plan.problems.len(), 2, "{:?}", plan.problems);
    }

    #[test]
    fn a_missing_module_is_refused_until_it_is_forgotten() {
        let state = tracked(&[("gone", ModuleState::Installed)]);
        let refused = plan(&core(), &[], &state, &[]);
        assert!(
            refused.problems[0].contains("--forget gone"),
            "{:?}",
            refused.problems
        );

        let forgotten = plan(&core(), &[], &state, &["gone".into()]);
        assert!(forgotten.problems.is_empty());
        assert_eq!(forgotten.forget, ["gone"]);
        assert!(!forgotten.is_empty());
    }

    #[test]
    fn only_missing_modules_can_be_forgotten() {
        let state = tracked(&[("weather", ModuleState::Installed)]);
        let plan = plan(
            &core(),
            &[weather()],
            &state,
            &["weather".into(), "never".into()],
        );
        assert_eq!(plan.problems.len(), 2, "{:?}", plan.problems);
    }

    #[test]
    fn bad_and_repeated_ids_are_refused() {
        let mut module = weather();
        module.schema.push(Migration {
            id: "0001_forecasts",
            sql: "",
        });
        module
            .updates
            .push(Update::new("Bad-Id", "", Stage::AfterSchema, nothing));
        let plan = plan(&core(), &[module], &State::default(), &[]);
        assert_eq!(plan.problems.len(), 2, "{:?}", plan.problems);
        assert!(plan.schema.is_empty(), "nothing of the module is planned");
    }
}
