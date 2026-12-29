use crate::{Content, LANGCODE, Result};

/// One page of the sitemap.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SitemapEntry {
    /// Where the page is, without the address of the site.
    pub path: String,
    /// Unix time the live version was saved.
    pub modified: i64,
}

impl Content {
    /// How many nodes of these types are published and not marked as left out
    /// of search engines.
    pub async fn sitemap_count(&self, types: &[String]) -> Result<i64> {
        Ok(sqlx::query_scalar!(
            r#"SELECT count(*) AS "count!" FROM entity
            JOIN revision_translation AS live
                ON live.revision_id = current_revision AND live.langcode = $1
            WHERE entity_type = 'node' AND bundle = ANY($2) AND live.published
            AND NOT jsonb_path_exists(live.fields,
                '$.*[*] ? (@.type == "meta" && @.value.noindex == true)')"#,
            LANGCODE,
            types
        )
        .fetch_one(&self.db)
        .await?)
    }

    /// The nodes of these types that are published, oldest first so that pages
    /// do not shift when new content comes.
    pub async fn sitemap_entries(
        &self,
        types: &[String],
        limit: i64,
        offset: i64,
    ) -> Result<Vec<SitemapEntry>> {
        let rows = sqlx::query!(
            r#"SELECT entity.id, path_alias.alias AS "alias?",
                extract(epoch FROM revision.created_at)::bigint AS "modified!"
            FROM entity
            JOIN revision_translation AS live
                ON live.revision_id = current_revision AND live.langcode = $1
            JOIN revision ON revision.id = current_revision
            LEFT JOIN path_alias ON path_alias.entity_id = entity.id
            WHERE entity_type = 'node' AND bundle = ANY($2) AND live.published
            AND NOT jsonb_path_exists(live.fields,
                '$.*[*] ? (@.type == "meta" && @.value.noindex == true)')
            ORDER BY entity.id LIMIT $3 OFFSET $4"#,
            LANGCODE,
            types,
            limit,
            offset
        )
        .fetch_all(&self.db)
        .await?;
        Ok(rows
            .into_iter()
            .map(|row| SitemapEntry {
                path: row.alias.unwrap_or_else(|| format!("/node/{}", row.id)),
                modified: row.modified,
            })
            .collect())
    }
}
