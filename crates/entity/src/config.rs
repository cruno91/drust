//! Stores site configuration, such as content types, by name.

use serde::{Serialize, de::DeserializeOwned};
use sqlx::{PgConnection, PgPool, types::Json};

use crate::{Error, Result};

/// Image styles are stored under this prefix, followed by the style's ID.
pub const IMAGE_STYLE_PREFIX: &str = "image_style.";

/// The rest of the names that start with the prefix. The items are locked
/// until the transaction ends, so that none can be deleted before what
/// depends on them is saved.
pub async fn names_locked(db: &mut PgConnection, prefix: &str) -> Result<Vec<String>> {
    let names = sqlx::query_scalar!(
        r#"SELECT substr(name, length($1) + 1) AS "name!" FROM config
        WHERE starts_with(name, $1) ORDER BY name FOR SHARE"#,
        prefix
    )
    .fetch_all(db)
    .await?;
    Ok(names)
}

/// Everything whose name starts with the prefix, by name.
pub async fn list<T>(db: &PgPool, prefix: &str) -> Result<Vec<T>>
where
    T: DeserializeOwned + Send + Unpin + 'static,
{
    let items = sqlx::query_scalar!(
        r#"SELECT data AS "data: Json<T>" FROM config WHERE starts_with(name, $1) ORDER BY name"#,
        prefix
    )
    .fetch_all(db)
    .await?;
    Ok(items.into_iter().map(|Json(item)| item).collect())
}

pub async fn get<T>(db: &PgPool, name: &str) -> Result<Option<T>>
where
    T: DeserializeOwned + Send + Unpin + 'static,
{
    let item = sqlx::query_scalar!(
        r#"SELECT data AS "data: Json<T>" FROM config WHERE name = $1"#,
        name
    )
    .fetch_optional(db)
    .await?;
    Ok(item.map(|Json(item)| item))
}

/// Like `get`, inside a transaction, and the item cannot change until it ends.
pub async fn get_locked<T>(db: &mut PgConnection, name: &str) -> Result<Option<T>>
where
    T: DeserializeOwned + Send + Unpin + 'static,
{
    let item = sqlx::query_scalar!(
        r#"SELECT data AS "data: Json<T>" FROM config WHERE name = $1 FOR SHARE"#,
        name
    )
    .fetch_optional(db)
    .await?;
    Ok(item.map(|Json(item)| item))
}

/// Adds an item. Fails with an error for the `id` field if the name is taken.
pub async fn create<T: Serialize + Sync>(
    db: &mut PgConnection,
    name: &str,
    item: &T,
) -> Result<()> {
    let added = sqlx::query!(
        "INSERT INTO config (name, data) VALUES ($1, $2) ON CONFLICT DO NOTHING",
        name,
        Json(item) as _
    )
    .execute(db)
    .await?;
    if added.rows_affected() == 0 {
        return Err(Error::invalid("id", "This ID is already in use."));
    }
    Ok(())
}

/// Changes an item, unless it is no longer the same as `original`: the version
/// that was edited.
pub async fn update<T>(db: &mut PgConnection, name: &str, original: &T, changed: &T) -> Result<()>
where
    T: Serialize + DeserializeOwned + PartialEq + Send + Sync + Unpin + 'static,
{
    let Json(current) = sqlx::query_scalar!(
        r#"SELECT data AS "data: Json<T>" FROM config WHERE name = $1 FOR UPDATE"#,
        name
    )
    .fetch_optional(&mut *db)
    .await?
    .ok_or(Error::NotFound)?;
    if current != *original {
        return Err(Error::Conflict);
    }
    sqlx::query!(
        "UPDATE config SET data = $2 WHERE name = $1",
        name,
        Json(changed) as _
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Stores an item without comparing it to what was there. For changes that
/// cover all configuration.
pub async fn put(db: &mut PgConnection, name: &str, item: &serde_json::Value) -> Result<()> {
    sqlx::query!(
        "INSERT INTO config (name, data) VALUES ($1, $2)
        ON CONFLICT (name) DO UPDATE SET data = excluded.data",
        name,
        item
    )
    .execute(db)
    .await?;
    Ok(())
}

pub async fn delete(db: &mut PgConnection, name: &str) -> Result<()> {
    sqlx::query!("DELETE FROM config WHERE name = $1", name)
        .execute(db)
        .await?;
    Ok(())
}
