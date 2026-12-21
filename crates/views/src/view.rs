use std::collections::BTreeMap;

use rustpal_auth::{AccountPermissions, PermissionId, PermissionRegistry};
use rustpal_core::{
    Access, CacheMetadata, EntityId, FieldType, FieldValue, PluginRegistry,
    is_date as is_date_text, is_date_time,
};
use rustpal_entity::{ACCESS_CONTENT, ContentType, FieldDefinition, Term, id_error, path_error};
use serde::{Deserialize, Serialize};

/// What views can use.
pub struct Known<'a> {
    pub field_types: &'a PluginRegistry<dyn FieldType>,
    pub types: &'a [ContentType],
    pub terms: &'a [EntityId],
}

/// A list of published content at its own path.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct View {
    pub id: String,
    pub label: String,
    pub path: String,
    /// Permission needed to see the list, besides viewing published content.
    pub permission: Option<String>,
    /// `None` lists every type.
    pub content_type: Option<String>,
    /// Content has to pass all of these.
    pub filters: Vec<Filter>,
    pub sort: Sort,
    pub page_size: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "test", rename_all = "snake_case")]
pub enum Filter {
    /// Has the term in any field.
    Tagged {
        term: EntityId,
    },
    TitleContains {
        text: String,
    },
    Contains {
        field: String,
        text: String,
    },
    Equals {
        field: String,
        value: FieldValue,
    },
    AtLeast {
        field: String,
        value: Bound,
    },
    AtMost {
        field: String,
        value: Bound,
    },
}

/// The limit of a range. Numbers compare as numbers and text, such as an ISO
/// date, as text. Saved views only had whole numbers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Bound {
    Int(i64),
    Float(f64),
    Text(String),
}

impl Bound {
    pub(crate) fn is_text(&self) -> bool {
        matches!(self, Self::Text(_))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sort {
    pub by: SortBy,
    pub descending: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SortBy {
    Created,
    Title,
    Field(String),
}

impl View {
    /// Everything with the term, newest first.
    pub fn of_term(term: &Term) -> Self {
        Self {
            id: String::new(),
            label: term.name.clone(),
            path: String::new(),
            permission: None,
            content_type: None,
            filters: vec![Filter::Tagged { term: term.id }],
            sort: Sort {
                by: SortBy::Created,
                descending: true,
            },
            page_size: 20,
        }
    }

    /// Whether the account may see the list.
    pub fn access(&self, permissions: &AccountPermissions) -> Access {
        let access = permissions.check(&ACCESS_CONTENT);
        let access = match &self.permission {
            Some(permission) => {
                access.and(permissions.check(&PermissionId::from(permission.clone())))
            }
            None => access,
        };
        let tags = self.cache_tags().collect();
        access.with_cache(CacheMetadata {
            tags,
            ..CacheMetadata::default()
        })
    }

    /// The terms it filters by.
    pub fn terms(&self) -> impl Iterator<Item = EntityId> {
        self.filters.iter().filter_map(|filter| match filter {
            Filter::Tagged { term } => Some(*term),
            _ => None,
        })
    }

    /// The tags to invalidate when the view, or a term it uses, changes.
    pub fn cache_tags(&self) -> impl Iterator<Item = String> {
        let terms = self.terms().map(|term| format!("term:{term}"));
        terms.chain([format!("view:{}", self.id)])
    }

    /// What is wrong with what the view lists, by form field.
    pub fn query_errors(&self, known: &Known<'_>) -> BTreeMap<String, String> {
        let mut errors = BTreeMap::new();
        let content_type = known
            .types
            .iter()
            .find(|kind| Some(&kind.id) == self.content_type.as_ref());
        if self.content_type.is_some() && content_type.is_none() {
            errors.insert("content_type".into(), "Choose a content type.".into());
        }
        let fields = content_type
            .map(|kind| kind.fields.as_slice())
            .unwrap_or_default();
        for (index, filter) in self.filters.iter().enumerate() {
            let error = match filter {
                Filter::Tagged { term } => {
                    (!known.terms.contains(term)).then_some("Choose a term.")
                }
                Filter::TitleContains { text } => blank_error(text),
                Filter::Contains { field, text } => {
                    field_error(fields, field, &["text", "long_text"]).or(blank_error(text))
                }
                Filter::Equals { field, value } => {
                    let fits = fields
                        .iter()
                        .find(|definition| definition.name == *field)
                        .and_then(|definition| known.field_types.get(&definition.field_type))
                        .is_some_and(|field_type| field_type.validate(value).is_ok());
                    let kinds = ["text", "integer", "boolean", "list", "email", "date"];
                    field_error(fields, field, &kinds)
                        .or((!fits || value.is_blank()).then_some("Enter a value."))
                }
                Filter::AtLeast { field, value } | Filter::AtMost { field, value } => {
                    bound_error(fields, field, value)
                }
            };
            if let Some(error) = error {
                errors.insert(format!("filters.{index}"), error.into());
            }
        }
        if let SortBy::Field(field) = &self.sort.by
            && let Some(error) = field_error(
                fields,
                field,
                &[
                    "text",
                    "integer",
                    "boolean",
                    "date",
                    "date_time",
                    "decimal",
                    "list",
                ],
            )
        {
            errors.insert("sort".into(), error.into());
        }
        if !(1..=100).contains(&self.page_size) {
            errors.insert("page_size".into(), "Enter a number from 1 to 100.".into());
        }
        errors
    }

    /// What is wrong with the view, by form field.
    pub fn errors(
        &self,
        known: &Known<'_>,
        permissions: &PermissionRegistry,
    ) -> BTreeMap<String, String> {
        let mut errors = self.query_errors(known);
        if let Some(error) = id_error(&self.id) {
            errors.insert("id".into(), error.into());
        }
        if self.label.trim().is_empty() {
            errors.insert("label".into(), "Enter a name.".into());
        }
        if let Some(error) = path_error(&self.path) {
            errors.insert("path".into(), error.into());
        }
        let exists = |id: &String| permissions.contains(&PermissionId::from(id.clone()));
        if !self.permission.as_ref().is_none_or(exists) {
            errors.insert("permission".into(), "Choose a permission.".into());
        }
        errors
    }
}

/// Dates are limited by text and numbers by numbers.
fn bound_error(fields: &[FieldDefinition], name: &str, bound: &Bound) -> Option<&'static str> {
    let kinds: &[&str] = if bound.is_text() {
        &["date", "date_time"]
    } else {
        &["integer", "decimal"]
    };
    field_error(fields, name, kinds).or_else(|| {
        let Bound::Text(text) = bound else {
            return None;
        };
        let is_date = fields
            .iter()
            .any(|field| field.name == name && field.field_type == "date");
        let fits = if is_date {
            is_date_text(text)
        } else {
            is_date_time(text)
        };
        (!fits).then_some("Enter a valid date or time.")
    })
}

fn blank_error(text: &str) -> Option<&'static str> {
    text.trim().is_empty().then_some("Enter some text.")
}

fn field_error(
    fields: &[FieldDefinition],
    name: &str,
    field_types: &[&str],
) -> Option<&'static str> {
    let usable = fields
        .iter()
        .any(|field| field.name == name && field_types.contains(&field.field_type.as_str()));
    (!usable).then_some("Choose a field of the content type.")
}
