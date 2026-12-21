use rustpal_auth::UserId;
use rustpal_core::EntityId;
use sqlx::{PgConnection, types::Json};

use crate::{Fields, LANGCODE};

/// Adds an entity that does not keep earlier versions, such as a term.
pub async fn create_entity(
    db: &mut PgConnection,
    entity_type: &str,
    bundle: &str,
    owner: Option<UserId>,
    title: &str,
    fields: &Fields,
) -> sqlx::Result<EntityId> {
    let id = sqlx::query_scalar!(
        "INSERT INTO entity (entity_type, bundle, owner_id) VALUES ($1, $2, $3) RETURNING id",
        entity_type,
        bundle,
        owner.map(|owner| owner.0)
    )
    .fetch_one(&mut *db)
    .await?;
    let revision = sqlx::query_scalar!(
        "INSERT INTO revision (entity_id, author_id) VALUES ($1, $2) RETURNING id",
        id,
        owner.map(|owner| owner.0)
    )
    .fetch_one(&mut *db)
    .await?;
    sqlx::query!(
        "INSERT INTO revision_translation (revision_id, langcode, title, state, published, fields)
        VALUES ($1, $2, $3, 'published', true, $4)",
        revision,
        LANGCODE,
        title,
        Json(fields) as _
    )
    .execute(&mut *db)
    .await?;
    sqlx::query!(
        "UPDATE entity SET current_revision = $2, latest_revision = $2 WHERE id = $1",
        id,
        revision
    )
    .execute(db)
    .await?;
    Ok(EntityId(id))
}

/// Changes an entity that does not keep earlier versions.
pub async fn update_entity(
    db: &mut PgConnection,
    id: EntityId,
    title: &str,
    fields: &Fields,
) -> sqlx::Result<()> {
    sqlx::query!(
        "UPDATE revision_translation SET title = $1, fields = $2
        FROM entity WHERE revision_id = current_revision AND entity.id = $3 AND langcode = $4",
        title,
        Json(fields) as _,
        id.0,
        LANGCODE
    )
    .execute(db)
    .await?;
    Ok(())
}
