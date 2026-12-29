use std::time::{SystemTime, UNIX_EPOCH};

use rustpal_cache::invalidate;
use rustpal_core::EntityId;

use crate::{
    Content, ContentType, LANGCODE, Node, Result,
    content::{changed_tags, set_alias},
    path_pattern::PathPattern,
};

/// The most numbers tried at the end of a path before giving up.
const MAX_SUFFIX: u32 = 1000;

/// How far one batch of regenerating paths goes.
pub const REGENERATE_BATCH: i64 = 100;

/// What a batch of regenerating paths did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Regenerated {
    /// How many paths changed.
    pub changed: usize,
    /// Where the next batch starts, or `None` when there is nothing more.
    pub next: Option<i64>,
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|time| i64::try_from(time.as_secs()).ok())
        .unwrap_or_default()
}

impl Content {
    /// The path that the content type's pattern gives the node, made unique
    /// with `-2`, `-3` and so on. `None` when the type has no pattern, or the
    /// pattern gives nothing for this node.
    pub async fn pattern_alias(
        &self,
        content_type: &ContentType,
        node: &Node,
    ) -> Result<Option<String>> {
        let Some(pattern) = content_type
            .path_pattern
            .as_deref()
            .and_then(|text| PathPattern::parse(text).ok())
        else {
            return Ok(None);
        };
        let Some(base) = pattern.generate(node, now()) else {
            return Ok(None);
        };
        let own = node.id.map(|id| id.0);
        for number in 1..=MAX_SUFFIX {
            let candidate = if number == 1 {
                base.clone()
            } else {
                format!("{base}-{number}")
            };
            if !self.path_is_taken(&candidate, own).await? {
                return Ok(Some(candidate));
            }
        }
        Ok(None)
    }

    /// Whether a page of the site, a view, other content or a redirect made
    /// for other content has the path.
    async fn path_is_taken(&self, path: &str, own: Option<i64>) -> Result<bool> {
        if self.reserved_paths.contains(path) || path.starts_with("/api/") {
            return Ok(true);
        }
        Ok(sqlx::query_scalar!(
            r#"SELECT (
                EXISTS (SELECT FROM path_alias WHERE alias = $1 AND entity_id IS DISTINCT FROM $2)
                OR EXISTS (SELECT FROM redirect WHERE source = $1
                    AND (target_entity IS DISTINCT FROM $2 OR $2 IS NULL))
            ) AS "taken!""#,
            path,
            own
        )
        .fetch_one(&self.db)
        .await?)
    }

    /// Gives the nodes of a type, after `after`, the paths their type's
    /// pattern makes. With `only_missing`, nodes that have a path keep it.
    /// Old paths redirect, as with any change of path.
    pub async fn regenerate_paths(
        &self,
        content_type: &ContentType,
        only_missing: bool,
        after: i64,
    ) -> Result<Regenerated> {
        let ids = sqlx::query_scalar!(
            "SELECT id FROM entity WHERE entity_type = 'node' AND bundle = $1 AND id > $2
            ORDER BY id LIMIT $3",
            content_type.id,
            after,
            REGENERATE_BATCH
        )
        .fetch_all(&self.db)
        .await?;
        let next = (i64::try_from(ids.len()).unwrap_or_default() == REGENERATE_BATCH)
            .then(|| ids.last().copied())
            .flatten();
        let mut changed = 0;
        for node in self.load_many(&ids).await? {
            let Some(EntityId(id)) = node.id else {
                continue;
            };
            if only_missing && node.alias.is_some() {
                continue;
            }
            let Some(alias) = self.pattern_alias(content_type, &node).await? else {
                continue;
            };
            if node.alias.as_deref() == Some(alias.as_str()) {
                continue;
            }
            let mut tx = self.db.begin().await?;
            set_alias(&mut tx, Some(&alias), id).await?;
            sqlx::query!(
                "UPDATE revision_translation SET alias = $2
                WHERE langcode = $3
                AND revision_id = (SELECT current_revision FROM entity WHERE id = $1)",
                id,
                alias,
                LANGCODE
            )
            .execute(&mut *tx)
            .await?;
            invalidate(&mut tx, &changed_tags(&node)).await?;
            tx.commit().await?;
            changed += 1;
        }
        Ok(Regenerated { changed, next })
    }
}
