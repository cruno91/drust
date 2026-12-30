//! In-memory cache that is invalidated by tag, across every server.

use std::time::Instant;

use drust_core::CacheMetadata;
use sqlx::{PgConnection, PgPool};

/// A point in time in the database.
///
/// Take one before reading the data for a cached value. Changes made while the
/// value is being built then invalidate it.
#[derive(Debug, Clone)]
pub struct Snapshot(String);

impl Snapshot {
    pub async fn take(db: &PgPool) -> sqlx::Result<Self> {
        sqlx::query_scalar!(r#"SELECT pg_current_snapshot()::text AS "snapshot!""#)
            .fetch_one(db)
            .await
            .map(Self)
    }
}

#[derive(Clone)]
struct Entry<V> {
    value: V,
    tags: Vec<String>,
    expires: Option<Instant>,
    snapshot: Snapshot,
}

#[derive(Clone)]
pub struct Cache<V> {
    db: PgPool,
    entries: moka::sync::Cache<String, Entry<V>>,
}

impl<V: Clone + Send + Sync + 'static> Cache<V> {
    pub fn new(db: PgPool, capacity: u64) -> Self {
        Self {
            db,
            entries: moka::sync::Cache::new(capacity),
        }
    }

    pub async fn get(&self, key: &str) -> sqlx::Result<Option<V>> {
        let Some(entry) = self.entries.get(key) else {
            return Ok(None);
        };
        let expired = entry
            .expires
            .is_some_and(|expires| expires <= Instant::now());
        if expired || self.is_stale(&entry).await? {
            self.entries.invalidate(key);
            return Ok(None);
        }
        Ok(Some(entry.value))
    }

    /// Stores a value built from data read after `snapshot`. The key must
    /// include everything named in the metadata's contexts.
    pub fn set(&self, key: String, value: V, metadata: &CacheMetadata, snapshot: Snapshot) {
        if !metadata.is_cacheable() {
            return;
        }
        let entry = Entry {
            value,
            tags: metadata
                .tags
                .iter()
                .cloned()
                .chain([EVERYTHING.to_owned()])
                .collect(),
            expires: metadata.max_age.map(|age| Instant::now() + age),
            snapshot,
        };
        self.entries.insert(key, entry);
    }

    async fn is_stale(&self, entry: &Entry<V>) -> sqlx::Result<bool> {
        sqlx::query_scalar!(
            r#"SELECT EXISTS (
                SELECT FROM cache_tags
                WHERE tag = ANY($1)
                    AND NOT pg_visible_in_snapshot(invalidated_by, $2::text::pg_snapshot)
            ) AS "stale!""#,
            &entry.tags,
            entry.snapshot.0
        )
        .fetch_one(&self.db)
        .await
    }
}

/// The tag that every entry has, so that [`invalidate_all`] reaches them all.
pub const EVERYTHING: &str = "*";

/// Invalidates every cached value, on every server. For upgrades and
/// `drust cache-clear`, when code that built the values has changed.
pub async fn invalidate_all(db: &mut PgConnection) -> sqlx::Result<()> {
    invalidate(db, &[EVERYTHING.to_owned()]).await
}

/// Invalidates everything cached with any of these tags. Call it in the
/// transaction that changes the data, so that both take effect together.
pub async fn invalidate(db: &mut PgConnection, tags: &[String]) -> sqlx::Result<()> {
    // Sorted, so that concurrent transactions lock the rows in the same order.
    sqlx::query!(
        "INSERT INTO cache_tags (tag, invalidated_by)
        SELECT DISTINCT tag, pg_current_xact_id() FROM unnest($1::text[]) AS tag ORDER BY tag
        ON CONFLICT (tag) DO UPDATE SET invalidated_by = excluded.invalidated_by",
        tags
    )
    .execute(db)
    .await?;
    Ok(())
}
