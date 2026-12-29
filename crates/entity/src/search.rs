//! Full-text search of published content.
//!
//! Only the live version of published content is indexed, and the index is
//! written in the transaction that saves it. A row is also only used while its
//! `revision_id` is the live revision, so a missed update can hide content but
//! never show content that visitors may not see.

use std::collections::HashMap;

use rustpal_core::{EntityId, FieldType, FieldValue, PluginRegistry};
use serde::{Deserialize, Serialize};
use sqlx::{Connection, PgConnection, PgPool, types::Json};

use crate::{Content, ContentType, LANGCODE, Node, Result, node::Fields};

/// What is kept of a text for the snippets.
const BODY_LIMIT: usize = 20_000;
/// What goes into the index in all, for all weights. A search vector holds at
/// most 1 MB, which text of about 200,000 characters can already reach.
const INDEXED_LIMIT: usize = 100_000;
/// What is kept of a title and of the names of terms, before the text.
const TITLE_LIMIT: usize = 1_000;
const TERMS_LIMIT: usize = 5_000;
/// Results on one page.
pub const SEARCH_PAGE_SIZE: i64 = 20;
/// How many nodes a reindex job handles at once.
pub const REINDEX_BATCH: i64 = 200;
/// The job that rebuilds the index.
pub const REINDEX_JOB: &str = "search.reindex";
/// The job that indexes some nodes again.
pub const REINDEX_NODES_JOB: &str = "search.reindex_nodes";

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

/// Asks for a rebuild of the whole index. Only one pass runs at a time, on all
/// servers: if one is running, it starts again from the beginning when it
/// ends. Part of the transaction that makes the rebuild necessary.
pub async fn enqueue_reindex(db: &mut PgConnection) -> Result<()> {
    queue_pass(db, true).await
}

/// Like `enqueue_reindex`, but does nothing while a pass runs. For checks that
/// find the index incomplete, which it is while a pass is under way.
pub async fn enqueue_reindex_if_idle(db: &mut PgConnection) -> Result<()> {
    queue_pass(db, false).await
}

async fn queue_pass(db: &mut PgConnection, restart_if_busy: bool) -> Result<()> {
    // One transaction, or a savepoint inside the caller's: the row stays
    // locked from the first statement to the commit, so that passes are not
    // started twice by servers that ask at the same moment.
    let mut tx = db.begin().await?;
    let state = sqlx::query!("SELECT running FROM search_reindex_state FOR UPDATE")
        .fetch_one(&mut *tx)
        .await?;
    // A pass whose jobs all failed for good is not running any more.
    let alive = sqlx::query_scalar!(
        r#"SELECT EXISTS (
            SELECT FROM jobs WHERE kind = $1 AND attempts < max_attempts
        ) AS "alive!""#,
        REINDEX_JOB
    )
    .fetch_one(&mut *tx)
    .await?;
    if state.running && alive {
        if restart_if_busy {
            sqlx::query!("UPDATE search_reindex_state SET restart = true")
                .execute(&mut *tx)
                .await?;
        }
    } else {
        sqlx::query!("UPDATE search_reindex_state SET running = true, restart = false")
            .execute(&mut *tx)
            .await?;
        let pass = next_pass(&mut tx).await?;
        add_pass_job(&mut tx, 0, Some(pass)).await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Numbers the passes, in a row of the settings table that export and import
/// do not know. Batches of an older pass stop instead of going on.
async fn next_pass(db: &mut PgConnection) -> Result<i64> {
    Ok(sqlx::query_scalar!(
        r#"INSERT INTO config (name, data) VALUES ('search_pass', '1'::jsonb)
        ON CONFLICT (name) DO UPDATE SET data = to_jsonb((config.data #>> '{}')::bigint + 1)
        RETURNING (data #>> '{}')::bigint AS "pass!""#
    )
    .fetch_one(db)
    .await?)
}

async fn current_pass(db: &mut PgConnection) -> Result<i64> {
    Ok(sqlx::query_scalar!(
        r#"SELECT (data #>> '{}')::bigint AS "pass!" FROM config WHERE name = 'search_pass'"#
    )
    .fetch_optional(db)
    .await?
    .unwrap_or(0))
}

/// Whether a batch belongs to the pass that is running. Batches queued before
/// passes were numbered have no number, and count as current.
pub async fn is_current_pass(db: &PgPool, pass: Option<i64>) -> Result<bool> {
    let Some(pass) = pass else {
        return Ok(true);
    };
    Ok(current_pass(&mut *db.acquire().await?).await? == pass)
}

async fn add_pass_job(db: &mut PgConnection, after: i64, pass: Option<i64>) -> Result<()> {
    sqlx::query!(
        "INSERT INTO jobs (kind, payload)
        VALUES ($1, jsonb_build_object('after', $2::bigint, 'pass', $3::bigint))",
        REINDEX_JOB,
        after,
        pass
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Called when the last batch of a pass is done: starts again if something
/// asked for that meanwhile, and otherwise ends the pass. Does nothing for a
/// pass that is no longer the current one, such as a batch that ran twice.
pub async fn finish_reindex(db: &PgPool, pass: Option<i64>) -> Result<()> {
    let mut tx = db.begin().await?;
    let state = sqlx::query!("SELECT restart FROM search_reindex_state FOR UPDATE")
        .fetch_one(&mut *tx)
        .await?;
    if let Some(pass) = pass
        && current_pass(&mut tx).await? != pass
    {
        return Ok(());
    }
    if state.restart {
        sqlx::query!("UPDATE search_reindex_state SET restart = false")
            .execute(&mut *tx)
            .await?;
        let pass = next_pass(&mut tx).await?;
        add_pass_job(&mut tx, 0, Some(pass)).await?;
    } else {
        sqlx::query!("UPDATE search_reindex_state SET running = false")
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(())
}

/// The next batch of a pass.
pub async fn enqueue_reindex_batch(
    db: &mut PgConnection,
    after: i64,
    pass: Option<i64>,
) -> Result<()> {
    add_pass_job(db, after, pass).await
}

/// Asks for these nodes to be indexed again, in jobs of one batch each. For
/// changes that only affect some content, such as the name of a term.
pub async fn enqueue_reindex_nodes(db: &mut PgConnection, ids: &[i64]) -> Result<()> {
    for chunk in ids.chunks(usize::try_from(REINDEX_BATCH).unwrap_or(200)) {
        sqlx::query!(
            "INSERT INTO jobs (kind, payload) VALUES ($1, jsonb_build_object('ids', $2::bigint[]))",
            REINDEX_NODES_JOB,
            chunk
        )
        .execute(&mut *db)
        .await?;
    }
    Ok(())
}

/// The ids of the nodes that refer to the entity, such as a term.
pub async fn referring_nodes(db: &mut PgConnection, target: i64) -> Result<Vec<i64>> {
    Ok(sqlx::query_scalar!(
        r#"SELECT DISTINCT entity_id AS "id!" FROM entity_ref WHERE target_id = $1 ORDER BY 1"#,
        target
    )
    .fetch_all(db)
    .await?)
}

/// Whether the words say nothing to search for, such as only operators, or
/// only words that are too common to count.
pub async fn is_empty_search(db: &PgPool, language: SearchLanguage, text: &str) -> Result<bool> {
    Ok(sqlx::query_scalar!(
        r#"SELECT numnode(websearch_to_tsquery($1::text::regconfig, $2)) = 0 AS "empty!""#,
        language.as_str(),
        text
    )
    .fetch_one(db)
    .await?)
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
    // Locked, so that a term that is being renamed is waited for: the rename
    // then also finds this node among those that have the term.
    let terms = sqlx::query_scalar!(
        r#"SELECT title AS "title!" FROM entity
        JOIN revision_translation ON revision_id = current_revision AND langcode = $1
        WHERE entity.id = ANY($2) AND entity_type = 'term'
        FOR SHARE OF revision_translation"#,
        LANGCODE,
        &term_ids
    )
    .fetch_all(&mut *db)
    .await?
    .join(" ");

    // The title is shown above the snippet, so the snippet is of the text.
    let body = limited(&text, BODY_LIMIT);
    let title = limited(&live.title, TITLE_LIMIT);
    let terms = limited(&terms, TERMS_LIMIT);
    let words = limited(&text, INDEXED_LIMIT - TITLE_LIMIT - TERMS_LIMIT);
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
        title,
        words,
        terms,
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
    /// The words say nothing to search for, such as only operators.
    pub nothing_to_search: bool,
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
                nothing_to_search: false,
            });
        }
        let language = SearchLanguage::current(&mut *self.db.acquire().await?).await?;
        if is_empty_search(&self.db, language, text).await? {
            return Ok(SearchPage {
                hits: vec![],
                page,
                pages: 1,
                total: 0,
                nothing_to_search: true,
            });
        }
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
                nothing_to_search: false,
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
        let mut nodes: HashMap<i64, Node> = self
            .load_many(&ids)
            .await?
            .into_iter()
            .filter_map(|node| Some((node.id?.0, node)))
            .collect();
        // Matched by ID, and only what is published when it is loaded: content
        // that was deleted or taken offline meanwhile is left out.
        let hits = rows
            .into_iter()
            .filter_map(|row| {
                let node = nodes.remove(&row.id).filter(Node::is_published)?;
                Some(SearchHit {
                    node,
                    snippet: highlight(&row.snippet),
                })
            })
            .collect();
        Ok(SearchPage {
            hits,
            page,
            pages,
            total,
            nothing_to_search: false,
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
        self.reindex_nodes(&ids).await?;
        Ok(
            if i64::try_from(ids.len()).unwrap_or(i64::MAX) < REINDEX_BATCH {
                None
            } else {
                ids.last().copied()
            },
        )
    }

    /// Indexes these nodes again. Ones that do not exist are skipped.
    pub async fn reindex_nodes(&self, ids: &[i64]) -> Result<()> {
        let types = self.types().await?;
        for id in ids {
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
        Ok(())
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
