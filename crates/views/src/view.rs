use std::collections::BTreeMap;

use rustpal_auth::{AccountPermissions, PermissionId};
use rustpal_core::{Access, CacheMetadata, EntityId, FieldValue};
use rustpal_entity::{ACCESS_CONTENT, Content, Error, FieldDefinition, Result, Term};
use serde::{Deserialize, Serialize};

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
        value: i64,
    },
    AtMost {
        field: String,
        value: i64,
    },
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

    /// The tags to invalidate when the view, or a term it uses, changes.
    pub fn cache_tags(&self) -> impl Iterator<Item = String> {
        let terms = self.filters.iter().filter_map(|filter| match filter {
            Filter::Tagged { term } => Some(format!("term:{term}")),
            _ => None,
        });
        terms.chain([format!("view:{}", self.id)])
    }

    /// Checks what the view lists, by form field.
    pub(crate) async fn query_errors(&self, content: &Content) -> Result<BTreeMap<String, String>> {
        let mut errors = BTreeMap::new();
        let fields = match &self.content_type {
            Some(id) => match content.content_type(id).await {
                Ok(content_type) => content_type.fields,
                Err(Error::UnknownType(_)) => {
                    errors.insert("content_type".into(), "Choose a content type.".into());
                    vec![]
                }
                Err(error) => return Err(error),
            },
            None => vec![],
        };
        for (index, filter) in self.filters.iter().enumerate() {
            let error = match filter {
                Filter::Tagged { term } => match content.term(*term).await {
                    Ok(_) => None,
                    Err(Error::NotFound) => Some("Choose a term."),
                    Err(error) => return Err(error),
                },
                Filter::TitleContains { text } => blank_error(text),
                Filter::Contains { field, text } => {
                    field_error(&fields, field, &["text", "long_text"]).or(blank_error(text))
                }
                Filter::Equals { field, value } => {
                    let fits = fields
                        .iter()
                        .find(|definition| definition.name == *field)
                        .and_then(|definition| content.field_types.get(&definition.field_type))
                        .is_some_and(|field_type| field_type.validate(value).is_ok());
                    field_error(&fields, field, &["text", "integer", "boolean"])
                        .or((!fits || value.is_blank()).then_some("Enter a value."))
                }
                Filter::AtLeast { field, .. } | Filter::AtMost { field, .. } => {
                    field_error(&fields, field, &["integer"])
                }
            };
            if let Some(error) = error {
                errors.insert(format!("filters.{index}"), error.into());
            }
        }
        if let SortBy::Field(field) = &self.sort.by
            && let Some(error) = field_error(&fields, field, &["text", "integer", "boolean"])
        {
            errors.insert("sort".into(), error.into());
        }
        if !(1..=100).contains(&self.page_size) {
            errors.insert("page_size".into(), "Enter a number from 1 to 100.".into());
        }
        Ok(errors)
    }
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
