//! The status page on a site made as `drust setup` makes it.

#![allow(clippy::unwrap_used)]

mod common;

use std::{collections::BTreeSet, sync::Arc};

use drust_upgrade::{Options, Upgrade};
use drust_web::{modules, setup};
use object_store::memory::InMemory;
use serde_json::Value;
use sqlx::PgPool;

use common::{Client, PASSWORD};

/// What `drust setup` does: the upgrade on start, with the modules of the
/// program, then the administrator.
async fn set_up(db: &PgPool) -> Upgrade {
    let upgrade = Upgrade::new(
        db.clone(),
        modules(db, Arc::new(InMemory::new())).unwrap(),
        "test",
    );
    upgrade.run(Options::default()).await.unwrap();
    setup(db, "admin", PASSWORD).await.unwrap();
    upgrade
}

async fn checks(db: &PgPool) -> Vec<Value> {
    let admin = Client::build(db, false).log_in("admin").await;
    let props = admin.get("/admin/reports/status").await.props();
    props["checks"].as_array().unwrap().clone()
}

fn line<'a>(checks: &'a [Value], title: &str) -> &'a Value {
    let found: Vec<_> = checks
        .iter()
        .filter(|check| check["title"] == title)
        .collect();
    assert_eq!(found.len(), 1, "{checks:#?}");
    found[0]
}

#[sqlx::test(migrations = false)]
async fn a_site_that_was_just_set_up_has_no_updates_waiting(db: PgPool) {
    let upgrade = set_up(&db).await;
    let plan = upgrade.plan(&[]).await.unwrap();
    assert!(plan.is_empty() && plan.problems.is_empty(), "{plan}");

    let checks = checks(&db).await;
    let updates = line(&checks, "Database updates");
    assert_eq!(updates["severity"], "fine", "{updates}");
    assert_eq!(updates["message"], "Up to date.");
    assert_eq!(line(&checks, "Database")["severity"], "fine");
}

#[sqlx::test(migrations = false)]
async fn an_upgrade_that_has_not_run_is_a_problem(db: PgPool) {
    set_up(&db).await;
    // As after installing a drust with one more migration.
    sqlx::query!(
        "DELETE FROM _sqlx_migrations WHERE version = (SELECT max(version) FROM _sqlx_migrations)"
    )
    .execute(&db)
    .await
    .unwrap();

    let checks = checks(&db).await;
    let updates = line(&checks, "Database updates");
    assert_eq!(updates["severity"], "problem", "{updates}");
    assert_eq!(
        updates["message"],
        "Some updates have not run. Run drust upgrade."
    );
}

#[sqlx::test(migrations = false)]
async fn no_two_lines_of_the_status_page_have_the_same_title(db: PgPool) {
    set_up(&db).await;
    let checks = checks(&db).await;
    let mut seen = BTreeSet::new();
    for check in &checks {
        let title = check["title"].as_str().unwrap();
        assert!(seen.insert(title), "{title} twice in {checks:#?}");
    }
    assert!(seen.len() > 3, "{seen:?}");
}

#[sqlx::test(migrations = false)]
async fn the_line_about_database_updates_follows_the_one_about_the_database(db: PgPool) {
    set_up(&db).await;
    let checks = checks(&db).await;
    let titles: Vec<_> = checks
        .iter()
        .map(|check| check["title"].as_str().unwrap())
        .collect();
    let database = titles
        .iter()
        .position(|title| *title == "Database")
        .unwrap();
    assert_eq!(
        titles.get(database + 1),
        Some(&"Database updates"),
        "{titles:?}"
    );
}
