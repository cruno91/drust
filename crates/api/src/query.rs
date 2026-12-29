//! Filters, sorting, search and paging of lists: `filter[field][op]=value`,
//! `sort=-created,title`, `q=words` and `page[offset]=20`.
//!
//! They become a [`rustpal_views::Selection`], so that lists in the API and
//! views find content the same way.

use rustpal_core::FieldValue;
use rustpal_entity::{ContentType, FieldDefinition};
use rustpal_views::{Bound, Filter, Sort, SortBy};
use serde_json::Value;

use crate::{
    Api,
    problem::{Problem, Result},
    write,
};

/// The furthest that `page[offset]` goes. Deeper pages are slow, so a client
/// that needs everything reads by the ID cursor instead.
pub(crate) const MAX_OFFSET: i64 = 10_000;
const MAX_SORT_KEYS: usize = 5;

/// What the query string asks for besides what `Options` handles.
#[derive(Debug, Default)]
pub(crate) struct ListQuery {
    pub filters: Vec<Filter>,
    /// Empty means newest first, by ID, which can be read with a cursor.
    pub sort: Vec<Sort>,
    pub offset: Option<i64>,
    /// The name of the first thing that was used, for messages.
    pub first: Option<String>,
}

impl ListQuery {
    /// Whether the list needs more than the plain newest-first query.
    pub fn is_plain(&self) -> bool {
        self.first.is_none()
    }

    /// Whether the list is read by the cursor, which only works for the order
    /// of the IDs.
    pub fn uses_cursor(&self) -> bool {
        self.sort.is_empty() && self.offset.is_none()
    }

    pub async fn parse(
        api: &Api,
        content_type: &ContentType,
        pairs: &[(String, String)],
    ) -> Result<Self> {
        let mut query = Self::default();
        let mut note = |name: &str| {
            query.first.get_or_insert_with(|| name.to_owned());
        };
        let mut found_filters = vec![];
        let mut sort_text = None;
        let mut words = None;
        for (key, value) in pairs {
            if let Some(rest) = key.strip_prefix("filter[") {
                note(key);
                found_filters.push((key.as_str(), rest, value.as_str()));
            } else if key == "sort" {
                note(key);
                sort_text = Some(value.as_str());
            } else if key == "q" && !value.trim().is_empty() {
                note(key);
                words = Some(value.trim().to_owned());
            } else if key == "page[offset]" {
                note(key);
                let offset = value
                    .parse::<i64>()
                    .ok()
                    .filter(|offset| (0..=MAX_OFFSET).contains(offset))
                    .ok_or_else(|| {
                        let detail = format!("Send a whole number from 0 to {MAX_OFFSET}.");
                        Problem::parameter(key, detail)
                    })?;
                query.offset = Some(offset);
            }
        }
        for (key, rest, value) in found_filters {
            query
                .filters
                .push(filter(api, content_type, key, rest, value).await?);
        }
        if let Some(words) = words {
            query.filters.push(Filter::Keywords { text: words });
        }
        let has_words = query
            .filters
            .iter()
            .any(|filter| matches!(filter, Filter::Keywords { .. }));
        match sort_text {
            Some(text) => query.sort = sorts(content_type, text, has_words)?,
            // Words are best matched first.
            None if has_words => {
                query.sort = vec![Sort {
                    by: SortBy::Relevance,
                    descending: true,
                }];
            }
            None => {}
        }
        Ok(query)
    }
}

fn text_like(field: &FieldDefinition) -> bool {
    matches!(
        field.field_type.as_str(),
        "text" | "long_text" | "rich_text" | "email" | "list"
    )
}

/// `filter[price][gte]` gives `price` and `gte`.
fn split(rest: &str) -> Option<(&str, &str)> {
    let (name, rest) = rest.split_once(']')?;
    let op = match rest {
        "" => "eq",
        rest => rest.strip_prefix('[')?.strip_suffix(']')?,
    };
    Some((name, op))
}

async fn filter(
    api: &Api,
    content_type: &ContentType,
    key: &str,
    rest: &str,
    value: &str,
) -> Result<Filter> {
    let bad = |detail: &str| Problem::parameter(key, detail);
    let (name, op) = split(rest).ok_or_else(|| {
        bad("Write it as filter[field][op]=value, with op one of eq, gte, lte and contains.")
    })?;
    if name == "title" {
        return match op {
            "contains" => Ok(Filter::TitleContains {
                text: value.to_owned(),
            }),
            _ => Err(bad("The title can only be filtered with contains.")),
        };
    }
    let field = content_type
        .fields
        .iter()
        .find(|field| field.name == name)
        .ok_or_else(|| bad(&format!("`{name}` is not a field of {}.", content_type.id)))?;
    let kind = field.field_type.as_str();
    match op {
        "contains" if text_like(field) => Ok(Filter::Contains {
            field: name.to_owned(),
            text: value.to_owned(),
        }),
        "contains" => Err(bad("contains only works for text.")),
        "gte" | "lte" => {
            let bound = match kind {
                "integer" => Bound::Int(value.parse().map_err(|_| bad("Send a whole number."))?),
                "decimal" => Bound::Float(
                    value
                        .parse()
                        .ok()
                        .filter(|number: &f64| number.is_finite())
                        .ok_or_else(|| bad("Send a number."))?,
                ),
                "date" | "date_time" | "text" | "email" | "list" => Bound::Text(value.to_owned()),
                _ => {
                    return Err(bad(
                        "This kind of field cannot be compared with gte or lte.",
                    ));
                }
            };
            let field = name.to_owned();
            Ok(if op == "gte" {
                Filter::AtLeast {
                    field,
                    value: bound,
                }
            } else {
                Filter::AtMost {
                    field,
                    value: bound,
                }
            })
        }
        "eq" => {
            let json = match kind {
                "integer" => Value::from(
                    value
                        .parse::<i64>()
                        .map_err(|_| bad("Send a whole number."))?,
                ),
                "decimal" => Value::from(
                    value
                        .parse::<f64>()
                        .ok()
                        .filter(|number| number.is_finite())
                        .ok_or_else(|| bad("Send a number."))?,
                ),
                "boolean" => match value {
                    "true" => Value::Bool(true),
                    "false" => Value::Bool(false),
                    _ => return Err(bad("Send true or false.")),
                },
                "rich_text" | "link" => {
                    return Err(bad("This kind of field cannot be compared with eq."));
                }
                _ => Value::String(value.to_owned()),
            };
            let parsed = write::parse(api, field, json).await?;
            // A reference to something that does not exist finds nothing.
            let value = parsed.unwrap_or(FieldValue::Ref(rustpal_core::EntityId(0)));
            Ok(Filter::Equals {
                field: name.to_owned(),
                value,
            })
        }
        _ => Err(bad(
            "The operator must be one of eq, gte, lte and contains.",
        )),
    }
}

fn sorts(content_type: &ContentType, text: &str, has_words: bool) -> Result<Vec<Sort>> {
    let bad = |detail: String| Problem::parameter("sort", detail);
    let mut sorts = vec![];
    for key in text.split(',').map(str::trim).filter(|key| !key.is_empty()) {
        let (name, descending) = match key.strip_prefix('-') {
            Some(name) => (name, true),
            None => (key, false),
        };
        let by = match name {
            "created" => SortBy::Created,
            "title" => SortBy::Title,
            "relevance" if has_words => {
                if key != name {
                    return Err(bad("Best matches always come first: use relevance.".into()));
                }
                sorts.push(Sort {
                    by: SortBy::Relevance,
                    descending: true,
                });
                continue;
            }
            "relevance" => return Err(bad("relevance needs the parameter q.".into())),
            name => {
                let field = content_type.fields.iter().find(|field| field.name == name);
                let orderable = field.is_some_and(|field| {
                    matches!(
                        field.field_type.as_str(),
                        "integer" | "decimal" | "date" | "date_time" | "text" | "email" | "list"
                    )
                });
                if !orderable {
                    let detail = format!(
                        "`{name}` is not created, title, relevance or a field with a value that can be put in order."
                    );
                    return Err(bad(detail));
                }
                SortBy::Field(name.to_owned())
            }
        };
        sorts.push(Sort { by, descending });
    }
    if sorts.len() > MAX_SORT_KEYS {
        return Err(bad(format!("Use at most {MAX_SORT_KEYS} keys.")));
    }
    Ok(sorts)
}
