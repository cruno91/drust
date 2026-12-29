//! Full-text search of published content.
//!
//! Only the live version of published content is indexed, and the index is
//! written in the transaction that saves it. A row is also only used while its
//! `revision_id` is the live revision, so a missed update can hide content but
//! never show content that visitors may not see.

use rustpal_core::{EntityId, FieldType, FieldValue, PluginRegistry};
use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, PgPool, types::Json};

use crate::{Content, ContentType, LANGCODE, Node, Result, node::Fields};

/// What is kept of a text for the snippets.
const BODY_LIMIT: usize = 20_000;
/// What goes into the index for one weight. A search vector can hold 1 MB.
const INDEXED_LIMIT: usize = 200_000;
/// Results on one page.
pub const SEARCH_PAGE_SIZE: i64 = 20;
/// How many nodes a reindex job handles at once.
pub const REINDEX_BATCH: i64 = 200;
/// The job that rebuilds the index.
pub const REINDEX_JOB: &str = "search.reindex";

/// The Postgres text search configuration of the site, which decides how words
/// are cut up and shortened. A fixed list, because the value ends up in SQL.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchLanguage {
    /// No shortening of words, for any language.
    #[default]
    Simple,
    Danish,
    Dutch,
    English,
    Finnish,
    French,
    German,
    Italian,
    Norwegian,
    Portuguese,
    Russian,
    Spanish,
    Swedish,
}

impl SearchLanguage {
    pub const ALL: [Self; 13] = [
        Self::Simple,
        Self::Danish,
        Self::Dutch,
        Self::English,
        Self::Finnish,
        Self::French,
        Self::German,
        Self::Italian,
        Self::Norwegian,
        Self::Portuguese,
        Self::Russian,
        Self::Spanish,
        Self::Swedish,
    ];

    /// The name of the configuration in Postgres.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Simple => "simple",
            Self::Danish => "danish",
            Self::Dutch => "dutch",
            Self::English => "english",
            Self::Finnish => "finnish",
            Self::French => "french",
            Self::German => "german",
            Self::Italian => "italian",
            Self::Norwegian => "norwegian",
            Self::Portuguese => "portuguese",
            Self::Russian => "russian",
            Self::Spanish => "spanish",
            Self::Swedish => "swedish",
        }
    }

    /// The language the site is set to search in. It is kept in the settings
    /// of the site, which the `layout` crate edits.
    pub async fn current(db: &mut PgConnection) -> Result<Self> {
        #[derive(Deserialize)]
        struct Settings {
            #[serde(default)]
            search_language: SearchLanguage,
        }
        let settings = sqlx::query_scalar!(
            r#"SELECT data AS "data: Json<Settings>" FROM config WHERE name = 'site'"#
        )
        .fetch_optional(db)
        .await?;
        Ok(settings
            .map(|Json(settings)| settings.search_language)
            .unwrap_or_default())
    }
}

/// Asks for a rebuild of the whole index, unless one that has not started is
/// waiting. Part of the transaction that makes it necessary.
pub async fn enqueue_reindex(db: &mut PgConnection) -> Result<()> {
    sqlx::query!(
        "INSERT INTO jobs (kind, payload)
        SELECT $1, '{\"after\": 0}'::jsonb
        WHERE NOT EXISTS (
            SELECT FROM jobs WHERE kind = $1 AND payload = '{\"after\": 0}'::jsonb
                AND attempts < max_attempts AND (locked_until IS NULL OR locked_until < now())
        )",
        REINDEX_JOB
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Makes the index of a node match its live version: indexed if it is
/// published, and not there otherwise.
pub(crate) async fn index_node(
    db: &mut PgConnection,
    field_types: &PluginRegistry<dyn FieldType>,
    content_type: &ContentType,
    id: i64,
    language: SearchLanguage,
) -> Result<()> {
    let live = sqlx::query!(
        r#"SELECT revision_id, title, fields AS "fields: Json<Fields>" FROM entity
        JOIN revision_translation ON revision_id = current_revision AND langcode = $1
        WHERE entity.id = $2 AND entity_type = 'node' AND published"#,
        LANGCODE,
        id
    )
    .fetch_optional(&mut *db)
    .await?;
    let Some(live) = live else {
        sqlx::query!("DELETE FROM search_index WHERE entity_id = $1", id)
            .execute(db)
            .await?;
        return Ok(());
    };

    let mut text = String::new();
    let mut term_ids = Vec::new();
    for field in &content_type.fields {
        let values = live.fields.0.get(&field.name).into_iter().flatten();
        for value in values {
            let words = match (field.field_type.as_str(), value) {
                ("term", FieldValue::Ref(EntityId(term))) => {
                    term_ids.push(*term);
                    None
                }
                ("list", FieldValue::Text(key)) => field
                    .options
                    .iter()
                    .find(|option| option.key == *key)
                    .map(|option| option.label.clone()),
                _ => field_types
                    .get(&field.field_type)
                    .and_then(|field_type| field_type.search_text(value)),
            };
            if let Some(words) = words {
                text.push_str(&words);
                text.push(' ');
            }
        }
    }
    let terms = sqlx::query_scalar!(
        r#"SELECT title AS "title!" FROM entity
        JOIN revision_translation ON revision_id = current_revision AND langcode = $1
        WHERE entity.id = ANY($2) AND entity_type = 'term'"#,
        LANGCODE,
        &term_ids
    )
    .fetch_all(&mut *db)
    .await?
    .join(" ");

    // The title is shown above the snippet, so the snippet is of the text.
    let body = limited(&text, BODY_LIMIT);
    sqlx::query!(
        "INSERT INTO search_index (entity_id, langcode, bundle, revision_id, document, body)
        VALUES ($1, $2, $3, $4,
            setweight(to_tsvector($5::text::regconfig, $6), 'A')
            || setweight(to_tsvector($5::text::regconfig, $7), 'B')
            || setweight(to_tsvector($5::text::regconfig, $8), 'C'),
            $9)
        ON CONFLICT (entity_id, langcode) DO UPDATE SET bundle = excluded.bundle,
            revision_id = excluded.revision_id, document = excluded.document, body = excluded.body",
        id,
        LANGCODE,
        content_type.id,
        live.revision_id,
        language.as_str(),
        limited(&live.title, INDEXED_LIMIT),
        limited(&text, INDEXED_LIMIT),
        limited(&terms, INDEXED_LIMIT),
        body
    )
    .execute(db)
    .await?;
    Ok(())
}

/// At most `limit` characters. The two control characters that mark the
/// highlights of a snippet are dropped, so that text cannot add its own.
fn limited(text: &str, limit: usize) -> String {
    let text: String = text
        .chars()
        .filter(|char| !matches!(char, '\u{2}' | '\u{3}' | '\0'))
        .take(limit)
        .collect();
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// What a visitor searched for.
#[derive(Debug, Clone, Default)]
pub struct SearchQuery {
    /// What they typed. Quoted phrases, `-word` and `or` work.
    pub text: String,
    /// Content types to look in. Empty means all.
    pub types: Vec<String>,
    /// Counting from 1.
    pub page: u32,
}

/// One result.
#[derive(Debug)]
pub struct SearchHit {
    pub node: Node,
    /// Part of the text with the words found in `<mark>`. Safe HTML: all the
    /// text in it is escaped.
    pub snippet: String,
}

/// One page of results.
#[derive(Debug)]
pub struct SearchPage {
    pub hits: Vec<SearchHit>,
    pub page: u32,
    pub pages: u32,
    /// Results on all pages.
    pub total: i64,
}

impl Content {
    /// Finds published content by its words, best match first. The caller has
    /// to have checked that the visitor may see published content, which is
    /// all that `Node::access` asks for such content. Nothing else is in the
    /// index.
    pub async fn search_published(&self, query: &SearchQuery) -> Result<SearchPage> {
        let page = query.page.max(1);
        let text = query.text.trim();
        if text.is_empty() {
            return Ok(SearchPage {
                hits: vec![],
                page,
                pages: 1,
                total: 0,
            });
        }
        let language = SearchLanguage::current(&mut *self.db.acquire().await?).await?;
        let config = language.as_str();
        let total = sqlx::query_scalar!(
            r#"SELECT count(*) AS "total!" FROM search_index AS si
            JOIN entity ON entity.id = si.entity_id AND entity.current_revision = si.revision_id
            JOIN revision_translation AS live
                ON live.revision_id = si.revision_id AND live.langcode = si.langcode
            WHERE entity.entity_type = 'node' AND live.published AND si.langcode = $1
                AND si.document @@ websearch_to_tsquery($2::text::regconfig, $3)
                AND (cardinality($4::text[]) = 0 OR si.bundle = ANY($4))"#,
            LANGCODE,
            config,
            text,
            &query.types
        )
        .fetch_one(&self.db)
        .await?;
        let pages = u32::try_from((total + SEARCH_PAGE_SIZE - 1) / SEARCH_PAGE_SIZE)
            .unwrap_or(u32::MAX)
            .max(1);
        if page > pages {
            return Ok(SearchPage {
                hits: vec![],
                page,
                pages,
                total,
            });
        }
        let rows = sqlx::query!(
            r#"SELECT found.id AS "id!", ts_headline($2::text::regconfig, si.body,
                websearch_to_tsquery($2::text::regconfig, $3),
                'StartSel=' || chr(2) || ', StopSel=' || chr(3) || ', MaxFragments=2, MaxWords=30, MinWords=10')
                AS "snippet!"
            FROM (
                SELECT entity.id, ts_rank_cd(si.document, websearch_to_tsquery($2::text::regconfig, $3), 32) AS rank
                FROM search_index AS si
                JOIN entity ON entity.id = si.entity_id AND entity.current_revision = si.revision_id
                JOIN revision_translation AS live
                    ON live.revision_id = si.revision_id AND live.langcode = si.langcode
                WHERE entity.entity_type = 'node' AND live.published AND si.langcode = $1
                    AND si.document @@ websearch_to_tsquery($2::text::regconfig, $3)
                    AND (cardinality($4::text[]) = 0 OR si.bundle = ANY($4))
                ORDER BY rank DESC, entity.id DESC LIMIT $5 OFFSET $6
            ) AS found
            JOIN search_index AS si ON si.entity_id = found.id AND si.langcode = $1
            ORDER BY found.rank DESC, found.id DESC"#,
            LANGCODE,
            config,
            text,
            &query.types,
            SEARCH_PAGE_SIZE,
            i64::from(page - 1) * SEARCH_PAGE_SIZE
        )
        .fetch_all(&self.db)
        .await?;
        let ids: Vec<i64> = rows.iter().map(|row| row.id).collect();
        let nodes = self.load_many(&ids).await?;
        let hits = nodes
            .into_iter()
            .zip(rows)
            .map(|(node, row)| SearchHit {
                node,
                snippet: highlight(&row.snippet),
            })
            .collect();
        Ok(SearchPage {
            hits,
            page,
            pages,
            total,
        })
    }

    /// Indexes the next nodes after `after`, in order of ID, and returns where
    /// to go on, or `None` when there are no more.
    pub async fn reindex_batch(&self, after: i64) -> Result<Option<i64>> {
        let ids = sqlx::query_scalar!(
            "SELECT id FROM entity WHERE entity_type = 'node' AND id > $1 ORDER BY id LIMIT $2",
            after,
            REINDEX_BATCH
        )
        .fetch_all(&self.db)
        .await?;
        let types = self.types().await?;
        for id in &ids {
            let mut tx = self.db.begin().await?;
            let bundle = sqlx::query_scalar!(
                "SELECT bundle FROM entity WHERE id = $1 AND entity_type = 'node' FOR SHARE",
                id
            )
            .fetch_optional(&mut *tx)
            .await?;
            let kind = bundle
                .as_ref()
                .and_then(|bundle| types.iter().find(|kind| kind.id == *bundle));
            if let Some(kind) = kind {
                let language = SearchLanguage::current(&mut tx).await?;
                index_node(&mut tx, &self.field_types, kind, *id, language).await?;
            }
            tx.commit().await?;
        }
        Ok(
            if i64::try_from(ids.len()).unwrap_or(i64::MAX) < REINDEX_BATCH {
                None
            } else {
                ids.last().copied()
            },
        )
    }
}

/// How many published nodes there are, and how many of them can be found.
pub async fn search_counts(db: &PgPool) -> Result<(i64, i64)> {
    let counts = sqlx::query!(
        r#"SELECT count(*) AS "published!",
            count(si.entity_id) AS "indexed!"
        FROM entity
        JOIN revision_translation AS live
            ON live.revision_id = current_revision AND live.langcode = $1
        LEFT JOIN search_index AS si ON si.entity_id = entity.id
            AND si.revision_id = current_revision AND si.langcode = live.langcode
        WHERE entity_type = 'node' AND live.published"#,
        LANGCODE
    )
    .fetch_one(db)
    .await?;
    Ok((counts.published, counts.indexed))
}

/// Escapes the snippet, and only then turns the markers into `<mark>`.
fn highlight(snippet: &str) -> String {
    let mut html = String::with_capacity(snippet.len() + 16);
    for char in snippet.chars() {
        match char {
            '&' => html.push_str("&amp;"),
            '<' => html.push_str("&lt;"),
            '>' => html.push_str("&gt;"),
            '"' => html.push_str("&quot;"),
            '\'' => html.push_str("&#39;"),
            '\u{2}' => html.push_str("<mark>"),
            '\u{3}' => html.push_str("</mark>"),
            other => html.push(other),
        }
    }
    html
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snippets_are_escaped_before_they_are_marked() {
        assert_eq!(
            highlight("a <script>\u{2}run\u{3} & \"x\""),
            "a &lt;script&gt;<mark>run</mark> &amp; &quot;x&quot;"
        );
    }

    #[test]
    fn text_cannot_add_highlight_markers() {
        assert_eq!(limited("a\u{2}b\u{3} c\0", 10), "ab c");
    }
}
