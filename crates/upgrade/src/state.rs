//! What the database says has been done.

use std::collections::{BTreeMap, BTreeSet};

use sqlx::PgConnection;

/// A drust migration in `_sqlx_migrations`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AppliedCore {
    pub version: i64,
    pub success: bool,
    pub checksum: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Kind {
    Schema,
    Update,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Schema => "schema",
            Self::Update => "update",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ModuleState {
    Installing,
    Installed,
}

/// Everything an upgrade needs to know about the database.
#[derive(Debug, Clone, Default)]
pub(crate) struct State {
    /// `None` when drust has never migrated this database.
    pub core: Option<Vec<AppliedCore>>,
    /// Whether `installed_modules` exists. Sites from before upgrades were
    /// tracked have drust's tables, but not this one.
    pub tracked: bool,
    pub modules: BTreeMap<String, ModuleState>,
    /// The module SQL and updates that have run, and the checksums of the SQL.
    pub applied: BTreeMap<(String, Kind, String), Option<Vec<u8>>>,
}

impl State {
    pub fn is_new_site(&self) -> bool {
        self.core.as_ref().is_none_or(Vec::is_empty)
    }

    pub fn applied_ids(&self, module: &str, kind: Kind) -> BTreeSet<&str> {
        self.applied
            .keys()
            .filter(|(m, k, _)| m == module && *k == kind)
            .map(|(_, _, id)| id.as_str())
            .collect()
    }

    pub async fn read(db: &mut PgConnection) -> sqlx::Result<Self> {
        let mut state = Self::default();
        if exists(db, "_sqlx_migrations").await? {
            state.core = Some(
                sqlx::query_as!(
                    AppliedCore,
                    "SELECT version, success, checksum FROM _sqlx_migrations ORDER BY version"
                )
                .fetch_all(&mut *db)
                .await?,
            );
        }
        state.tracked = exists(db, "installed_modules").await?;
        if !state.tracked {
            return Ok(state);
        }
        for row in sqlx::query!("SELECT id, state FROM installed_modules")
            .fetch_all(&mut *db)
            .await?
        {
            let module_state = if row.state == "installed" {
                ModuleState::Installed
            } else {
                ModuleState::Installing
            };
            state.modules.insert(row.id, module_state);
        }
        for row in sqlx::query!("SELECT module, kind, id, checksum FROM applied_updates")
            .fetch_all(&mut *db)
            .await?
        {
            let kind = if row.kind == "schema" {
                Kind::Schema
            } else {
                Kind::Update
            };
            state
                .applied
                .insert((row.module, kind, row.id), row.checksum);
        }
        Ok(state)
    }
}

async fn exists(db: &mut PgConnection, table: &str) -> sqlx::Result<bool> {
    sqlx::query_scalar!(r#"SELECT to_regclass($1) IS NOT NULL AS "exists!""#, table)
        .fetch_one(db)
        .await
}
