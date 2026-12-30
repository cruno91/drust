#![allow(clippy::unwrap_used)]

use std::time::Duration;

use drust_cache::{Cache, Snapshot, invalidate, invalidate_all};
use drust_core::CacheMetadata;
use sqlx::PgPool;

fn tagged(tag: &str) -> CacheMetadata {
    CacheMetadata::default().with_tag(tag)
}

async fn filled(db: &PgPool) -> Cache<&'static str> {
    let cache = Cache::new(db.clone(), 10);
    let snapshot = Snapshot::take(db).await.unwrap();
    cache.set("one".into(), "1", &tagged("node:1"), snapshot.clone());
    cache.set("two".into(), "2", &tagged("node:2"), snapshot);
    cache
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn invalidating_a_tag_affects_only_its_entries(db: PgPool) {
    let cache = filled(&db).await;
    invalidate(&mut db.acquire().await.unwrap(), &["node:1".into()])
        .await
        .unwrap();
    assert_eq!(cache.get("one").await.unwrap(), None);
    assert_eq!(cache.get("two").await.unwrap(), Some("2"));

    let snapshot = Snapshot::take(&db).await.unwrap();
    cache.set("one".into(), "new", &tagged("node:1"), snapshot);
    assert_eq!(cache.get("one").await.unwrap(), Some("new"));
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn invalidation_takes_effect_on_commit(db: PgPool) {
    let cache = filled(&db).await;
    let mut tx = db.begin().await.unwrap();
    invalidate(&mut tx, &["node:1".into()]).await.unwrap();
    assert_eq!(cache.get("one").await.unwrap(), Some("1"));
    tx.commit().await.unwrap();
    assert_eq!(cache.get("one").await.unwrap(), None);
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn a_value_built_during_a_change_is_not_kept(db: PgPool) {
    let cache = Cache::new(db.clone(), 10);
    let mut tx = db.begin().await.unwrap();
    invalidate(&mut tx, &["node:1".into()]).await.unwrap();
    // A reader starts now and sees the old data. A later, unrelated change
    // commits first.
    invalidate(&mut db.acquire().await.unwrap(), &["node:2".into()])
        .await
        .unwrap();
    let snapshot = Snapshot::take(&db).await.unwrap();
    tx.commit().await.unwrap();

    cache.set("one".into(), "old", &tagged("node:1"), snapshot);
    assert_eq!(cache.get("one").await.unwrap(), None);
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn lifetimes_are_respected(db: PgPool) {
    let cache = Cache::new(db.clone(), 10);
    let snapshot = Snapshot::take(&db).await.unwrap();
    cache.set(
        "never".into(),
        1,
        &CacheMetadata::uncacheable(),
        snapshot.clone(),
    );
    let brief = CacheMetadata::default().with_max_age(Duration::from_millis(1));
    cache.set("brief".into(), 2, &brief, snapshot);
    std::thread::sleep(Duration::from_millis(5));
    assert_eq!(cache.get("never").await.unwrap(), None);
    assert_eq!(cache.get("brief").await.unwrap(), None);
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn invalidating_everything_reaches_every_entry(db: PgPool) {
    let cache = filled(&db).await;
    let snapshot = Snapshot::take(&db).await.unwrap();
    cache.set("untagged".into(), "3", &CacheMetadata::default(), snapshot);
    invalidate_all(&mut db.acquire().await.unwrap())
        .await
        .unwrap();
    for key in ["one", "two", "untagged"] {
        assert_eq!(cache.get(key).await.unwrap(), None, "{key}");
    }

    // Values built afterwards are kept.
    let snapshot = Snapshot::take(&db).await.unwrap();
    cache.set("one".into(), "new", &tagged("node:1"), snapshot);
    assert_eq!(cache.get("one").await.unwrap(), Some("new"));
}
