//! Filters that visitors choose. Their values come from the address of the
//! page and are turned into ordinary filters, which are checked like any
//! other. A value that does not fit is left out, so the page still works.

use std::collections::{BTreeMap, BTreeSet};

use rustpal_core::{EntityId, FieldValue};
use rustpal_entity::{ContentType, FieldDefinition, Result, SearchLanguage, is_empty_search};
use serde::{Deserialize, Serialize};

use crate::{Bound, Filter, Known, SortBy, View, Views};

/// The longest text that is used as a value.
const LONGEST_VALUE: usize = 200;

/// A filter that visitors choose. The values are in the address, under `key`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExposedFilter {
    /// The name in the address. Ranges use `<key>_from` and `<key>_to`.
    pub key: String,
    /// What visitors see next to the input.
    pub label: String,
    pub kind: ExposedKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ExposedKind {
    /// Words to look for in the content.
    Keywords,
    /// One term of a vocabulary.
    Term { vocabulary: String },
    /// One value of a field.
    Equals { field: String },
    /// A field between two limits, such as dates.
    Range { field: String },
}

impl ExposedFilter {
    /// The names this filter reads from the address.
    fn names(&self) -> Vec<String> {
        match self.kind {
            ExposedKind::Range { .. } => {
                vec![format!("{}_from", self.key), format!("{}_to", self.key)]
            }
            _ => vec![self.key.clone()],
        }
    }
}

/// One thing to pick from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Choice {
    pub value: String,
    pub label: String,
}

/// How the page shows one filter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Control {
    pub key: String,
    pub label: String,
    /// `text`, `select`, `number`, `date` or `range` (two dates or numbers).
    pub input: &'static str,
    /// What was chosen, and the upper limit of a range.
    pub value: String,
    pub value_to: String,
    pub options: Vec<Choice>,
}

/// A view with what visitors chose, and the form for choosing it.
#[derive(Debug)]
pub struct Exposed {
    /// The view with the chosen filters added.
    pub view: View,
    pub controls: Vec<Control>,
    /// Whether any filter is in use.
    pub active: bool,
    /// Whether the result depends on the words that were typed. Such pages
    /// are not worth caching.
    pub keywords: bool,
}

impl View {
    /// What is wrong with the filters that visitors choose, by form field.
    pub fn exposed_errors(&self, known: &Known<'_>) -> BTreeMap<String, String> {
        let mut errors = BTreeMap::new();
        let content_type = known
            .types
            .iter()
            .find(|kind| Some(&kind.id) == self.content_type.as_ref());
        let mut names = BTreeSet::from(["page".to_owned()]);
        for (index, exposed) in self.exposed.iter().enumerate() {
            let error = key_error(&exposed.key)
                .or_else(|| {
                    exposed
                        .names()
                        .into_iter()
                        .any(|name| !names.insert(name))
                        .then_some("Use a name that no other filter uses.")
                })
                .or_else(|| {
                    exposed
                        .label
                        .trim()
                        .is_empty()
                        .then_some("Enter the words that visitors see.")
                })
                .or_else(|| kind_error(&exposed.kind, content_type));
            if let Some(error) = error {
                errors.insert(format!("exposed.{index}"), error.into());
            }
        }
        errors
    }
}

fn key_error(key: &str) -> Option<&'static str> {
    let fits = !key.is_empty()
        && key.len() <= 30
        && key
            .chars()
            .all(|char| char.is_ascii_lowercase() || char.is_ascii_digit() || char == '_');
    (!fits).then_some("Use lower case letters, numbers and underscores, up to 30.")
}

fn kind_error(kind: &ExposedKind, content_type: Option<&ContentType>) -> Option<&'static str> {
    let (field, allowed): (&str, &[&str]) = match kind {
        ExposedKind::Keywords | ExposedKind::Term { .. } => return None,
        ExposedKind::Equals { field } => (
            field,
            &["text", "integer", "boolean", "list", "email", "date"],
        ),
        ExposedKind::Range { field } => (field, &["date", "date_time", "integer", "decimal"]),
    };
    let Some(content_type) = content_type else {
        return Some("Choose a content type to use a field.");
    };
    let usable = content_type.fields.iter().any(|candidate| {
        candidate.name == field && allowed.contains(&candidate.field_type.as_str())
    });
    (!usable).then_some("Choose a field of the content type.")
}

impl Views {
    /// What visitors chose in `query`, as filters on the view, and the form to
    /// choose it again. Anything that does not fit is left out.
    pub async fn exposed(&self, view: &View, query: &BTreeMap<String, String>) -> Result<Exposed> {
        let types = self.content.types().await?;
        let content_type = types
            .iter()
            .find(|kind| Some(&kind.id) == view.content_type.as_ref());
        let mut shown = view.clone();
        let mut controls = Vec::new();
        let mut active = false;
        let mut keywords = false;
        for exposed in &view.exposed {
            let value = |name: &str| {
                query
                    .get(name)
                    .map(|value| value.chars().take(LONGEST_VALUE).collect::<String>())
                    .unwrap_or_default()
            };
            let mut control = Control {
                key: exposed.key.clone(),
                label: exposed.label.clone(),
                input: "text",
                value: value(&exposed.key),
                value_to: String::new(),
                options: vec![],
            };
            let mut candidates = Vec::new();
            match &exposed.kind {
                ExposedKind::Keywords => {
                    let text = control.value.trim();
                    // Words that say nothing, such as only operators, change
                    // nothing, instead of hiding everything.
                    if !text.is_empty() && !self.nothing_to_search(text).await? {
                        candidates.push(Filter::Keywords {
                            text: text.to_owned(),
                        });
                    }
                }
                ExposedKind::Term { vocabulary } => {
                    control.input = "select";
                    for term in self.content.terms(vocabulary).await? {
                        control.options.push(Choice {
                            value: term.id.to_string(),
                            label: term.name,
                        });
                    }
                    let chosen = control
                        .options
                        .iter()
                        .find(|choice| choice.value == control.value);
                    if let Some(id) = chosen.and_then(|choice| choice.value.parse().ok()) {
                        candidates.push(Filter::Tagged { term: EntityId(id) });
                    }
                }
                ExposedKind::Equals { field } => {
                    let definition = field_of(content_type, field);
                    if let Some(definition) = definition {
                        control.input = equals_input(definition, &mut control.options);
                        let text = control.value.trim();
                        if let Some(value) = field_value(definition, text) {
                            candidates.push(Filter::Equals {
                                field: field.clone(),
                                value,
                            });
                        }
                    }
                }
                ExposedKind::Range { field } => {
                    control.value = value(&format!("{}_from", exposed.key));
                    control.value_to = value(&format!("{}_to", exposed.key));
                    if let Some(definition) = field_of(content_type, field) {
                        control.input = "range";
                        let is_date =
                            matches!(definition.field_type.as_str(), "date" | "date_time");
                        control.options = vec![Choice {
                            value: if is_date { "date" } else { "number" }.into(),
                            label: String::new(),
                        }];
                        let low = bound(definition, control.value.trim(), false);
                        let high = bound(definition, control.value_to.trim(), true);
                        candidates.extend(low.map(|value| Filter::AtLeast {
                            field: field.clone(),
                            value,
                        }));
                        candidates.extend(high.map(|value| Filter::AtMost {
                            field: field.clone(),
                            value,
                        }));
                    }
                }
            }
            for candidate in candidates {
                // Checked as if it were the only filter of the view.
                let mut alone = view.clone();
                alone.filters = vec![candidate.clone()];
                alone.exposed = vec![];
                alone.sort.by = SortBy::Created;
                let errors = self
                    .with_known(&alone, |known| alone.query_errors(known))
                    .await?;
                if errors.is_empty() {
                    active = true;
                    keywords |= matches!(candidate, Filter::Keywords { .. });
                    shown.filters.push(candidate);
                }
            }
            controls.push(control);
        }
        Ok(Exposed {
            view: shown,
            controls,
            active,
            keywords,
        })
    }
}

impl Views {
    async fn nothing_to_search(&self, text: &str) -> Result<bool> {
        let language = SearchLanguage::current(&mut *self.db.acquire().await?).await?;
        is_empty_search(&self.db, language, text).await
    }
}

fn field_of<'a>(content_type: Option<&'a ContentType>, name: &str) -> Option<&'a FieldDefinition> {
    content_type?.fields.iter().find(|field| field.name == name)
}

/// The kind of input for a field, and its choices if it has any.
fn equals_input(field: &FieldDefinition, options: &mut Vec<Choice>) -> &'static str {
    match field.field_type.as_str() {
        "list" => {
            options.extend(field.options.iter().map(|option| Choice {
                value: option.key.clone(),
                label: option.label.clone(),
            }));
            "select"
        }
        "boolean" => {
            options.extend([
                Choice {
                    value: "1".into(),
                    label: "Yes".into(),
                },
                Choice {
                    value: "0".into(),
                    label: "No".into(),
                },
            ]);
            "select"
        }
        "integer" => "number",
        "date" => "date",
        _ => "text",
    }
}

fn field_value(field: &FieldDefinition, text: &str) -> Option<FieldValue> {
    if text.is_empty() {
        return None;
    }
    match field.field_type.as_str() {
        "text" | "email" | "list" => Some(FieldValue::Text(text.to_owned())),
        "integer" => text.parse().ok().map(FieldValue::Int),
        "boolean" => match text {
            "1" | "true" => Some(FieldValue::Bool(true)),
            "0" | "false" => Some(FieldValue::Bool(false)),
            _ => None,
        },
        "date" => Some(FieldValue::Date(text.to_owned())),
        _ => None,
    }
}

/// A limit of a range. A day limits a moment from its start or to its end.
fn bound(field: &FieldDefinition, text: &str, upper: bool) -> Option<Bound> {
    if text.is_empty() {
        return None;
    }
    match field.field_type.as_str() {
        "integer" => text.parse().ok().map(Bound::Int),
        "decimal" => text
            .parse::<f64>()
            .ok()
            .filter(|number| number.is_finite())
            .map(Bound::Float),
        "date" => Some(Bound::Text(text.to_owned())),
        "date_time" => {
            let time = if upper { "T23:59:59Z" } else { "T00:00:00Z" };
            Some(Bound::Text(format!("{text}{time}")))
        }
        _ => None,
    }
}
