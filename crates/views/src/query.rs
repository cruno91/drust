use rustpal_entity::{Error, LANGCODE, Node, Result, SearchLanguage};
use sqlx::{Postgres, QueryBuilder, types::Json};

use crate::{Bound, Filter, SortBy, View, Views};

/// One page of a view.
#[derive(Debug)]
pub struct Results {
    pub nodes: Vec<Node>,
    pub page: u32,
    pub pages: u32,
    /// Number of results on all pages.
    pub total: i64,
}

impl Views {
    /// Finds a page of results, counting from 1.
    pub async fn run(&self, view: &View, page: u32) -> Result<Results> {
        let language = match keywords(view) {
            Some(_) => Some(SearchLanguage::current(&mut *self.db.acquire().await?).await?),
            None => None,
        };
        let mut count = QueryBuilder::new("SELECT count(*)");
        push_matches(&mut count, view, language);
        let total: i64 = count.build_query_scalar().fetch_one(&self.db).await?;

        let size = i64::from(view.page_size.max(1));
        let pages = u32::try_from((total + size - 1) / size)
            .unwrap_or(u32::MAX)
            .max(1);
        if !(1..=pages).contains(&page) {
            return Err(Error::NotFound);
        }

        let mut ids = QueryBuilder::new("SELECT entity.id");
        push_matches(&mut ids, view, language);
        match &view.sort.by {
            SortBy::Relevance => match (&language, keywords(view)) {
                // A view without the filter is refused when it is saved. This
                // keeps an old one that has none in order.
                (Some(language), Some(text)) => {
                    ids.push(" ORDER BY (SELECT ts_rank_cd(si.document, ");
                    push_query(&mut ids, *language, text);
                    ids.push(", 32) FROM search_index AS si WHERE ")
                        .push(LIVE_ROW)
                        .push(")")
                }
                _ => ids.push(" ORDER BY created_at"),
            },
            SortBy::Created => ids.push(" ORDER BY created_at"),
            SortBy::Title => ids.push(" ORDER BY lower(title)"),
            SortBy::Field(field) => ids
                .push(" ORDER BY fields -> ")
                .push_bind(field.clone())
                .push(" -> 0 -> 'value'"),
        };
        ids.push(if view.sort.descending {
            " DESC"
        } else {
            " ASC"
        })
        .push(" NULLS LAST, entity.id DESC LIMIT ")
        .push_bind(size)
        .push(" OFFSET ")
        .push_bind(i64::from(page - 1) * size);
        let ids: Vec<i64> = ids.build_query_scalar().fetch_all(&self.db).await?;
        let nodes = self.content.load_many(&ids).await?;
        Ok(Results {
            nodes,
            page,
            pages,
            total,
        })
    }
}

/// Adds everything from `FROM` up to the sorting. Values only ever go in as
/// parameters.
fn push_matches(query: &mut QueryBuilder<Postgres>, view: &View, language: Option<SearchLanguage>) {
    query
        .push(" FROM entity JOIN revision_translation ON revision_id = current_revision")
        .push(" AND langcode = ")
        .push_bind(LANGCODE)
        .push(" WHERE entity_type = 'node' AND published");
    if let Some(content_type) = &view.content_type {
        query.push(" AND bundle = ").push_bind(content_type.clone());
    }
    for filter in &view.filters {
        match filter {
            Filter::Tagged { term } => {
                query
                    .push(" AND EXISTS (SELECT FROM entity_ref WHERE entity_id = entity.id")
                    .push(" AND target_id = ")
                    .push_bind(term.0)
                    .push(")");
            }
            Filter::TitleContains { text } => {
                query
                    .push(" AND strpos(lower(title), lower(")
                    .push_bind(text.trim().to_owned())
                    .push(")) > 0");
            }
            Filter::Keywords { text } => {
                if let Some(language) = language {
                    query
                        .push(" AND EXISTS (SELECT FROM search_index AS si WHERE ")
                        .push(LIVE_ROW)
                        .push(" AND si.document @@ ");
                    push_query(query, language, text);
                    query.push(")");
                }
            }
            Filter::Contains { field, text } => {
                push_any_value(query, field)
                    .push("strpos(lower(item ->> 'value'), lower(")
                    .push_bind(text.trim().to_owned())
                    .push(")) > 0)");
            }
            Filter::Equals { field, value } => {
                query
                    .push(" AND (fields -> ")
                    .push_bind(field.clone())
                    .push(") @> ")
                    .push_bind(Json(vec![value.clone()]));
            }
            Filter::AtLeast { field, value } => push_comparison(query, field, " >= ", value),
            Filter::AtMost { field, value } => push_comparison(query, field, " <= ", value),
        }
    }
}

/// The words of the first keywords filter.
fn keywords(view: &View) -> Option<&str> {
    view.filters.iter().find_map(|filter| match filter {
        Filter::Keywords { text } => Some(text.as_str()),
        _ => None,
    })
}

/// The row of the search index for the node being listed. Only the live
/// version counts, as for the search page.
const LIVE_ROW: &str = "si.entity_id = entity.id AND si.revision_id = entity.current_revision \
    AND si.langcode = revision_translation.langcode";

fn push_query(query: &mut QueryBuilder<Postgres>, language: SearchLanguage, text: &str) {
    query
        .push("websearch_to_tsquery(")
        .push_bind(language.as_str())
        .push("::text::regconfig, ")
        .push_bind(text.trim().to_owned())
        .push(")");
}

fn push_any_value<'q>(
    query: &'q mut QueryBuilder<Postgres>,
    field: &str,
) -> &'q mut QueryBuilder<Postgres> {
    query
        .push(" AND EXISTS (SELECT FROM jsonb_array_elements(fields -> ")
        .push_bind(field.to_owned())
        .push(") AS item WHERE ")
}

/// Compares numbers with numbers and text with text. Postgres does that for
/// JSON values, and it puts ISO dates in the right order.
fn push_comparison(
    query: &mut QueryBuilder<Postgres>,
    field: &str,
    operator: &'static str,
    value: &Bound,
) {
    let kind = if value.is_text() { "string" } else { "number" };
    push_any_value(query, field)
        .push("jsonb_typeof(item -> 'value') = '")
        .push(kind)
        .push("' AND item -> 'value'")
        .push(operator);
    match value {
        Bound::Int(number) => query.push("to_jsonb(").push_bind(*number),
        Bound::Float(number) => query.push("to_jsonb(").push_bind(*number),
        Bound::Text(text) => query.push("to_jsonb(").push_bind(text.clone()),
    }
    .push("))");
}
