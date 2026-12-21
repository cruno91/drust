use std::collections::{BTreeMap, BTreeSet};

use rustpal_core::{FieldType, PluginRegistry};
use serde::{Deserialize, Serialize};

use crate::{
    Error, Node, Result, Vocabulary,
    field_types::{MEDIA, TERM},
};

/// A kind of node, and the fields it has.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContentType {
    pub id: String,
    pub label: String,
    /// Whether changes to published content wait until someone publishes them.
    #[serde(default)]
    pub moderated: bool,
    pub fields: Vec<FieldDefinition>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldDefinition {
    pub name: String,
    pub label: String,
    /// ID of a registered field type.
    pub field_type: String,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub multiple: bool,
    /// Where a term field's terms come from.
    #[serde(default)]
    pub vocabulary: Option<String>,
    /// The image style that a media field shows its images in. Without one,
    /// the images are offered in several sizes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_style: Option<String>,
}

impl FieldDefinition {
    pub(crate) fn term_vocabulary(&self) -> Option<&str> {
        self.vocabulary
            .as_deref()
            .filter(|_| self.field_type == TERM)
    }
}

impl ContentType {
    /// The tag to invalidate when this content type changes.
    pub fn cache_tag(&self) -> String {
        format!("content_type:{}", self.id)
    }

    /// Stored values depend on a field's type, so that has to stay the same.
    pub fn check_change(&self, changed: &Self) -> Result<()> {
        let mut errors = BTreeMap::new();
        if changed.id != self.id {
            errors.insert("id".into(), "The ID cannot be changed.".into());
        }
        for (index, field) in changed.fields.iter().enumerate() {
            let saved = self.fields.iter().find(|saved| saved.name == field.name);
            let kind =
                |field: &FieldDefinition| (field.field_type.clone(), field.vocabulary.clone());
            if saved.is_some_and(|saved| kind(saved) != kind(field)) {
                errors.insert(
                    format!("fields.{index}.field_type"),
                    "The type of an existing field cannot be changed.".into(),
                );
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(Error::Invalid(errors))
        }
    }

    /// Checks the content type against what it can use.
    pub fn check(
        &self,
        field_types: &PluginRegistry<dyn FieldType>,
        vocabularies: &[Vocabulary],
        image_styles: &[String],
    ) -> Result<()> {
        let mut errors = BTreeMap::new();
        if let Some(error) = id_error(&self.id) {
            errors.insert("id".into(), error.into());
        }
        if self.label.trim().is_empty() {
            errors.insert("label".into(), "Enter a name.".into());
        }
        let mut names = BTreeSet::new();
        for (index, field) in self.fields.iter().enumerate() {
            let mut error = |key: &str, message: &str| {
                errors.insert(format!("fields.{index}.{key}"), message.into());
            };
            if let Some(message) = id_error(&field.name) {
                error("name", message);
            } else if !names.insert(&field.name) {
                error("name", "Another field already has this name.");
            }
            if field.label.trim().is_empty() {
                error("label", "Enter a label.");
            }
            let exists = |id| vocabularies.iter().any(|vocabulary| vocabulary.id == id);
            if field.field_type == TERM && !field.term_vocabulary().is_some_and(exists) {
                error("vocabulary", "Choose a vocabulary.");
            }
            let style_exists = |id: &str| image_styles.iter().any(|style| style == id);
            if let Some(style) = field.image_style.as_deref()
                && (field.field_type != MEDIA || !style_exists(style))
            {
                error("image_style", "Choose an image style.");
            }
            if field_types.get(&field.field_type).is_none() {
                error("field_type", "Choose a field type.");
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(Error::Invalid(errors))
        }
    }

    pub(crate) fn validate_node(
        &self,
        node: &Node,
        field_types: &PluginRegistry<dyn FieldType>,
    ) -> Result<()> {
        let mut errors = BTreeMap::new();
        if node.title.trim().is_empty() {
            errors.insert("title".into(), "Enter a title.".into());
        }
        if let Some(error) = node.alias.as_deref().and_then(path_error) {
            errors.insert("alias".into(), error.into());
        }
        for field in &self.fields {
            let values = node
                .fields
                .get(&field.name)
                .map(Vec::as_slice)
                .unwrap_or_default();
            let error = if field.required && values.is_empty() {
                Some("This field is required.".to_owned())
            } else if !field.multiple && values.len() > 1 {
                Some("Enter only one value.".to_owned())
            } else if let Some(field_type) = field_types.get(&field.field_type) {
                values
                    .iter()
                    .find_map(|value| field_type.validate(value).err())
                    .map(|error| error.to_string())
            } else {
                Some(format!(
                    "The field type `{}` is not installed.",
                    field.field_type
                ))
            };
            if let Some(error) = error {
                errors.insert(format!("fields.{}", field.name), error);
            }
        }
        for name in node.fields.keys() {
            if !self.fields.iter().any(|field| field.name == *name) {
                errors.insert(
                    format!("fields.{name}"),
                    "This field does not exist.".into(),
                );
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(Error::Invalid(errors))
        }
    }
}

/// What is wrong with an ID, if anything.
pub fn id_error(id: &str) -> Option<&'static str> {
    let valid = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_';
    let wrong = id.is_empty() || !id.chars().all(valid);
    wrong.then_some("Use lowercase letters, digits and underscores.")
}

/// What is wrong with a path for content or a view, if anything.
pub fn path_error(path: &str) -> Option<&'static str> {
    if !is_alias(path) {
        Some("Start with / and use lowercase letters, digits, hyphens and underscores.")
    } else if is_reserved(path) {
        Some("This path is used by the site itself.")
    } else {
        None
    }
}

/// Whether the path belongs to one of the site's own pages.
fn is_reserved(alias: &str) -> bool {
    matches!(
        alias.split('/').nth(1),
        Some("admin" | "api" | "assets" | "files" | "node" | "taxonomy" | "user")
    )
}

fn is_alias(alias: &str) -> bool {
    let is_part = |part: &str| {
        !part.is_empty()
            && part
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_'))
    };
    alias
        .strip_prefix('/')
        .is_some_and(|path| path.split('/').all(is_part))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aliases_are_plain_paths() {
        for alias in ["/about", "/news/2026/hello-world"] {
            assert!(is_alias(alias), "{alias}");
        }
        for alias in [
            "", "/", "about", "/about/", "//about", "/About", "/a?b", "/../x",
        ] {
            assert!(!is_alias(alias), "{alias}");
        }
        assert!(is_reserved("/admin") && is_reserved("/node/1"));
        assert!(!is_reserved("/administration") && !is_reserved("/news/admin"));
    }
}
