use std::collections::BTreeMap;

use rustpal_auth::{AccountPermissions, PermissionId, PermissionRegistry};
use rustpal_core::{
    Access, CacheMetadata, EntityId, FieldType, FieldValue, PluginRegistry, ReservedPaths,
    is_date as is_date_text, is_date_time,
};
use rustpal_entity::{ACCESS_CONTENT, ContentType, FieldDefinition, Term, id_error, path_error};
use serde::{Deserialize, Serialize};

use crate::exposed::{ExposedFilter, ExposedKind};

/// What views can use.
pub struct Known<'a> {
    pub field_types: &'a PluginRegistry<dyn FieldType>,
    pub types: &'a [ContentType],
    pub terms: &'a [EntityId],
    /// Paths of the pages that modules add.
    pub reserved_paths: &'a ReservedPaths,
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
    /// How the results are shown. Views saved before displays existed show
    /// teasers.
    #[serde(default)]
    pub display: Display,
    /// Starts a new heading whenever this changes from one result to the
    /// next. Sort by the same thing to get one heading for each value.
    #[serde(default)]
    pub group_by: Option<Column>,
    /// Filters that visitors choose, with the values in the address.
    #[serde(default)]
    pub exposed: Vec<ExposedFilter>,
}

/// How the results are shown.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Display {
    #[default]
    Teasers,
    List {
        columns: Vec<Column>,
    },
    Table {
        columns: Vec<Column>,
    },
}

impl Display {
    /// What to show for each result. Teasers have none.
    pub fn columns(&self) -> &[Column] {
        match self {
            Self::Teasers => &[],
            Self::List { columns } | Self::Table { columns } => columns,
        }
    }
}

/// One thing to show about each result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Column {
    Title,
    Created,
    Updated,
    /// The content type.
    Type,
    Field {
        name: String,
    },
    /// A field of the content that a content reference field refers to. The
    /// field can also be `title`.
    Referenced {
        via: String,
        field: String,
    },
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
    /// Has the words, as searched for on the site. The search language of the
    /// site decides what counts as the same word.
    Keywords {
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
    /// Best match for the keywords first. Needs a keywords filter.
    Relevance,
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
            display: Display::Teasers,
            group_by: None,
            exposed: vec![],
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

    /// The words at the top of each column.
    pub fn headings(&self, types: &[ContentType]) -> Vec<String> {
        let own = types
            .iter()
            .find(|kind| Some(&kind.id) == self.content_type.as_ref());
        let label = |fields: &[FieldDefinition], name: &str| {
            fields
                .iter()
                .find(|field| field.name == name)
                .map_or(name.to_owned(), |field| field.label.clone())
        };
        let own_fields = own.map(|kind| kind.fields.as_slice()).unwrap_or_default();
        let heading = |column: &Column| match column {
            Column::Title => "Title".to_owned(),
            Column::Created => "Created".to_owned(),
            Column::Updated => "Updated".to_owned(),
            Column::Type => "Type".to_owned(),
            Column::Field { name } => label(own_fields, name),
            Column::Referenced { via, field } => {
                // Only the types that the reference allows, as in `column_error`.
                let reference = own_fields.iter().find(|candidate| candidate.name == *via);
                let target = types
                    .iter()
                    .filter(|kind| {
                        reference.is_none_or(|reference| {
                            reference.content_types.is_empty()
                                || reference.content_types.contains(&kind.id)
                        })
                    })
                    .flat_map(|kind| &kind.fields)
                    .find(|candidate| candidate.name == *field);
                let field = if field == "title" {
                    "Title".to_owned()
                } else {
                    target.map_or(field.clone(), |target| target.label.clone())
                };
                format!("{}: {field}", label(own_fields, via))
            }
        };
        self.display.columns().iter().map(heading).collect()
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
                Filter::TitleContains { text } | Filter::Keywords { text } => blank_error(text),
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
        // The words can also be the ones that visitors type.
        let words = self
            .filters
            .iter()
            .any(|filter| matches!(filter, Filter::Keywords { .. }))
            || self
                .exposed
                .iter()
                .any(|exposed| matches!(exposed.kind, ExposedKind::Keywords));
        if self.sort.by == SortBy::Relevance && !words {
            errors.insert(
                "sort".into(),
                "Add a filter on words, or one that visitors fill in, or choose another order."
                    .into(),
            );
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
        for (index, column) in self.display.columns().iter().enumerate() {
            if let Some(error) = column_error(column, content_type, known.types) {
                errors.insert(format!("columns.{index}"), error);
            }
        }
        if let Some(column) = &self.group_by {
            let error = match self.display {
                Display::Teasers => Some("Show a list or a table to group the results.".to_owned()),
                _ => column_error(column, content_type, known.types),
            };
            if let Some(error) = error {
                errors.insert("group_by".into(), error);
            }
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
        errors.extend(self.exposed_errors(known));
        if let Some(error) = id_error(&self.id) {
            errors.insert("id".into(), error.into());
        }
        if self.label.trim().is_empty() {
            errors.insert("label".into(), "Enter a name.".into());
        }
        if let Some(error) = path_error(&self.path, known.reserved_paths) {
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

const CHOOSE_FIELD: &str = "Choose a field of the content type.";

/// What is wrong with a column, if anything.
fn column_error(
    column: &Column,
    content_type: Option<&ContentType>,
    types: &[ContentType],
) -> Option<String> {
    let fields = content_type.map(|kind| kind.fields.as_slice());
    let find = |fields: &'_ [FieldDefinition], name: &str| {
        fields.iter().find(|field| field.name == name).cloned()
    };
    match column {
        Column::Title | Column::Created | Column::Updated | Column::Type => None,
        Column::Field { name } => match fields.and_then(|fields| find(fields, name)) {
            Some(_) => None,
            None => Some(CHOOSE_FIELD.to_owned()),
        },
        Column::Referenced { via, field } => {
            let reference = fields
                .and_then(|fields| find(fields, via))
                .filter(|reference| reference.field_type == "content");
            let Some(reference) = reference else {
                return Some("Choose a content reference field of the content type.".to_owned());
            };
            if field == "title" {
                return None;
            }
            let allowed = |kind: &&ContentType| {
                reference.content_types.is_empty() || reference.content_types.contains(&kind.id)
            };
            let target = types
                .iter()
                .filter(allowed)
                .find_map(|kind| find(&kind.fields, field));
            match target {
                None => Some("Choose a field of the referenced content.".to_owned()),
                // Only one step is followed.
                Some(target) if target.field_type == "content" => {
                    Some("Choose a field that is not a content reference.".to_owned())
                }
                Some(_) => None,
            }
        }
    }
}
