//! Deleting content types and vocabularies. Something that is still in use is
//! refused, with everything that uses it named, so nothing is lost silently.
//! Only what has no meaning without it goes with it: its permissions.

use sqlx::PgConnection;

use rustpal_cache::invalidate;

use crate::{
    Content, Error, NODE_LIST_TAG, Result, access::type_permission, taxonomy::manage_terms,
};

const TYPE_PREFIX: &str = "content_type.";
const VOCABULARY_PREFIX: &str = "vocabulary.";

/// Says what uses something, or nothing if nothing does.
fn refusal(uses: Vec<String>) -> Result<()> {
    if uses.is_empty() {
        return Ok(());
    }
    Err(Error::invalid(
        "form",
        format!(
            "It cannot be deleted while it is in use: {}.",
            uses.join("; ")
        ),
    ))
}

fn plural(count: i64, one: &str, many: &str) -> String {
    if count == 1 {
        format!("1 {one}")
    } else {
        format!("{count} {many}")
    }
}

/// Locks the configuration item, which waits for whoever is saving content of
/// the type. Content is created with the item locked for sharing.
async fn lock(db: &mut PgConnection, name: &str) -> Result<()> {
    sqlx::query_scalar!("SELECT name FROM config WHERE name = $1 FOR UPDATE", name)
        .fetch_optional(db)
        .await?
        .map(drop)
        .ok_or(Error::NotFound)
}

/// The IDs of the content types that have a field that matches. Locked until
/// the transaction ends.
async fn types_with_field(
    db: &mut PgConnection,
    except: &str,
    field_type: Option<&str>,
    key: &str,
    id: &str,
) -> Result<Vec<String>> {
    let types = sqlx::query_scalar!(
        r#"SELECT substr(name, length($1) + 1) AS "id!" FROM config
        WHERE starts_with(name, $1) AND name <> $2 AND EXISTS (
            SELECT FROM jsonb_array_elements(data -> 'fields') AS field
            WHERE ($3::text IS NULL OR field ->> 'field_type' = $3)
                AND CASE WHEN $4 = 'vocabulary' THEN field ->> 'vocabulary' = $5
                    ELSE jsonb_exists(field -> 'content_types', $5) END
        ) ORDER BY name FOR SHARE"#,
        TYPE_PREFIX,
        format!("{TYPE_PREFIX}{except}"),
        field_type,
        key,
        id
    )
    .fetch_all(db)
    .await?;
    Ok(types)
}

async fn profile_uses(
    db: &mut PgConnection,
    field_type: Option<&str>,
    key: &str,
    id: &str,
) -> Result<bool> {
    let used = sqlx::query_scalar!(
        r#"SELECT EXISTS (
            SELECT FROM config, jsonb_array_elements(data -> 'fields') AS field
            WHERE name = 'accounts' AND ($1::text IS NULL OR field ->> 'field_type' = $1)
                AND CASE WHEN $2 = 'vocabulary' THEN field ->> 'vocabulary' = $3
                    ELSE jsonb_exists(field -> 'content_types', $3) END
        ) AS "used!""#,
        field_type,
        key,
        id
    )
    .fetch_one(db)
    .await?;
    Ok(used)
}

async fn remove_permissions(db: &mut PgConnection, permissions: &[String]) -> Result<()> {
    sqlx::query!(
        "DELETE FROM role_permissions WHERE permission = ANY($1)",
        permissions
    )
    .execute(db)
    .await?;
    Ok(())
}

impl Content {
    /// Deletes a content type that nothing uses: no content, no field of
    /// another type or of the profile that may refer to it, no view. Its
    /// permissions are taken away from the roles.
    pub async fn delete_type(&self, id: &str) -> Result<()> {
        let mut tx = self.db.begin().await?;
        let name = format!("{TYPE_PREFIX}{id}");
        lock(&mut tx, &name).await?;
        let mut uses = Vec::new();
        let count = sqlx::query_scalar!(
            r#"SELECT count(*) AS "count!" FROM entity WHERE entity_type = 'node' AND bundle = $1"#,
            id
        )
        .fetch_one(&mut *tx)
        .await?;
        if count > 0 {
            uses.push(plural(count, "piece of content", "pieces of content"));
        }
        for other in types_with_field(&mut tx, id, None, "content_types", id).await? {
            uses.push(format!("a field of the content type {other}"));
        }
        if profile_uses(&mut tx, None, "content_types", id).await? {
            uses.push("a field of the account settings".to_owned());
        }
        let views = sqlx::query_scalar!(
            r#"SELECT substr(name, 6) AS "id!" FROM config
            WHERE starts_with(name, 'view.') AND data ->> 'content_type' = $1
            ORDER BY name FOR SHARE"#,
            id
        )
        .fetch_all(&mut *tx)
        .await?;
        uses.extend(views.into_iter().map(|view| format!("the view {view}")));
        // Blocks are one item. Locked, so that none starts to use the type.
        sqlx::query_scalar!("SELECT name FROM config WHERE name = 'blocks' FOR SHARE")
            .fetch_optional(&mut *tx)
            .await?;
        let blocks = sqlx::query!(
            r#"SELECT block.position::int AS "number!", block.item ->> 'title' AS title FROM config,
                jsonb_array_elements(data) WITH ORDINALITY AS block (item, position)
            WHERE name = 'blocks'
                AND jsonb_exists(block.item -> 'show' -> 'content_types', $1)
            ORDER BY block.position"#,
            id
        )
        .fetch_all(&mut *tx)
        .await?;
        uses.extend(blocks.into_iter().map(|block| {
            match block.title.filter(|title| !title.is_empty()) {
                Some(title) => format!("the block {title}"),
                None => format!("block number {}", block.number),
            }
        }));
        refusal(uses)?;
        crate::config::delete(&mut tx, &name).await?;
        let permissions: Vec<String> = [
            ("create", ""),
            ("edit", " own"),
            ("edit", " any"),
            ("delete", " own"),
            ("delete", " any"),
        ]
        .iter()
        .map(|(verb, whose)| type_permission(verb, whose, id).to_string())
        .collect();
        remove_permissions(&mut tx, &permissions).await?;
        invalidate(
            &mut tx,
            &[
                "roles".to_owned(),
                NODE_LIST_TAG.to_owned(),
                format!("content_type:{id}"),
            ],
        )
        .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Deletes a vocabulary that nothing uses: no terms and no term field
    /// that takes terms from it. The permission to manage its terms goes.
    pub async fn delete_vocabulary(&self, id: &str) -> Result<()> {
        let mut tx = self.db.begin().await?;
        let name = format!("{VOCABULARY_PREFIX}{id}");
        lock(&mut tx, &name).await?;
        let mut uses = Vec::new();
        let count = sqlx::query_scalar!(
            r#"SELECT count(*) AS "count!" FROM entity WHERE entity_type = 'term' AND bundle = $1"#,
            id
        )
        .fetch_one(&mut *tx)
        .await?;
        if count > 0 {
            uses.push(plural(count, "term", "terms"));
        }
        for other in types_with_field(&mut tx, "", Some("term"), "vocabulary", id).await? {
            uses.push(format!("a field of the content type {other}"));
        }
        if profile_uses(&mut tx, Some("term"), "vocabulary", id).await? {
            uses.push("a field of the account settings".to_owned());
        }
        refusal(uses)?;
        crate::config::delete(&mut tx, &name).await?;
        remove_permissions(&mut tx, &[manage_terms(id).to_string()]).await?;
        invalidate(&mut tx, &["roles".to_owned()]).await?;
        tx.commit().await?;
        Ok(())
    }
}
