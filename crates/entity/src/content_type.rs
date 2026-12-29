use std::collections::{BTreeMap, BTreeSet};

use rustpal_core::{EntityId, FieldType, FieldValue, PluginRegistry, ReservedPaths};
use serde::{Deserialize, Serialize};

use crate::{
    Error, Fields, Node, Result, Vocabulary,
    field_types::{CONTENT, LIST, MEDIA, TERM},
};

/// A kind of node, and the fields it has.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "StoredContentType")]
pub struct ContentType {
    pub id: String,
    pub label: String,
    /// The ID of the workflow that content of this type goes through. Without
    /// one, content is either a draft or published.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workflow: Option<String>,
    /// Where a separate frontend shows a preview of this content. It has
    /// `{token}` and may have `{path}`; see `preview_url_error`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preview_url: Option<String>,
    pub fields: Vec<FieldDefinition>,
}

/// What is read from storage and files: content types from before there were
/// workflows have `moderated` instead.
#[derive(Deserialize)]
struct StoredContentType {
    id: String,
    label: String,
    #[serde(default)]
    moderated: bool,
    #[serde(default)]
    workflow: Option<String>,
    #[serde(default)]
    preview_url: Option<String>,
    fields: Vec<FieldDefinition>,
}

impl From<StoredContentType> for ContentType {
    fn from(stored: StoredContentType) -> Self {
        Self {
            id: stored.id,
            label: stored.label,
            workflow: stored
                .workflow
                .or_else(|| stored.moderated.then(|| "editorial".to_owned())),
            preview_url: stored.preview_url,
            fields: stored.fields,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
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
    /// What a list field offers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<ListOption>,
    /// The content types that a content reference may refer to. Empty means
    /// any type.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub content_types: Vec<String>,
}

/// One choice in a list field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListOption {
    /// What is stored. A machine name.
    pub key: String,
    /// What people see.
    pub label: String,
}

impl FieldDefinition {
    pub(crate) fn term_vocabulary(&self) -> Option<&str> {
        self.vocabulary
            .as_deref()
            .filter(|_| self.field_type == TERM)
    }

    /// Whether the value is one of the list's options. Other kinds of values
    /// always are.
    pub(crate) fn offers(&self, value: &FieldValue) -> bool {
        match (self.field_type.as_str(), value) {
            (LIST, FieldValue::Text(key)) => self.options.iter().any(|option| option.key == *key),
            _ => true,
        }
    }
}

/// What a content type is checked against: what the site has.
#[derive(Clone, Copy)]
pub struct TypeContext<'a> {
    pub field_types: &'a PluginRegistry<dyn FieldType>,
    pub vocabularies: &'a [Vocabulary],
    /// All the content types that the site will have, which can include the
    /// one being checked.
    pub types: &'a [ContentType],
    /// The IDs of the image styles.
    pub image_styles: &'a [String],
    /// The IDs of the workflows.
    pub workflows: &'a [String],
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

    /// Checks the content type against what the site has.
    pub fn check(&self, site: &TypeContext<'_>) -> Result<()> {
        let TypeContext {
            field_types,
            vocabularies,
            types,
            image_styles,
            workflows,
        } = *site;
        let mut errors = BTreeMap::new();
        if let Some(error) = id_error(&self.id) {
            errors.insert("id".into(), error.into());
        }
        if self.label.trim().is_empty() {
            errors.insert("label".into(), "Enter a name.".into());
        }
        if let Some(workflow) = &self.workflow
            && !workflows.contains(workflow)
        {
            errors.insert("workflow".into(), "Choose a workflow.".into());
        }
        if let Some(message) = self.preview_url.as_deref().and_then(preview_url_error) {
            errors.insert("preview_url".into(), message.into());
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
            if field.field_type == LIST
                && let Some(message) = options_error(&field.options)
            {
                error("options", message);
            }
            let known = |id: &String| *id == self.id || types.iter().any(|kind| kind.id == *id);
            if field.field_type == CONTENT && !field.content_types.iter().all(known) {
                error("content_types", "Choose content types that exist.");
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(Error::Invalid(errors))
        }
    }

    /// What is wrong with the values of the fields, by `fields.<name>`.
    pub fn check_fields(
        &self,
        fields: &Fields,
        field_types: &PluginRegistry<dyn FieldType>,
        // The content the fields belong to, which cannot refer to itself.
        own_id: Option<EntityId>,
    ) -> BTreeMap<String, String> {
        let mut errors = BTreeMap::new();
        for field in &self.fields {
            let values = fields
                .get(&field.name)
                .map(Vec::as_slice)
                .unwrap_or_default();
            let refers_to_itself = field.field_type == CONTENT
                && values
                    .iter()
                    .any(|value| matches!(value, FieldValue::Ref(id) if Some(*id) == own_id));
            let error = if field.required && values.is_empty() {
                Some("This field is required.".to_owned())
            } else if !field.multiple && values.len() > 1 {
                Some("Enter only one value.".to_owned())
            } else if refers_to_itself {
                Some("Content cannot refer to itself.".to_owned())
            } else if values.iter().any(|value| !field.offers(value)) {
                Some("Choose one of the options.".to_owned())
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
        for name in fields.keys() {
            if !self.fields.iter().any(|field| field.name == *name) {
                errors.insert(
                    format!("fields.{name}"),
                    "This field does not exist.".into(),
                );
            }
        }
        errors
    }

    pub(crate) fn validate_node(
        &self,
        node: &Node,
        field_types: &PluginRegistry<dyn FieldType>,
        taken: &ReservedPaths,
    ) -> Result<()> {
        let mut errors = BTreeMap::new();
        if node.title.trim().is_empty() {
            errors.insert("title".into(), "Enter a title.".into());
        }
        if let Some(error) = node
            .alias
            .as_deref()
            .and_then(|alias| path_error(alias, taken))
        {
            errors.insert("alias".into(), error.into());
        }
        errors.extend(self.check_fields(&node.fields, field_types, node.id));
        if errors.is_empty() {
            Ok(())
        } else {
            Err(Error::Invalid(errors))
        }
    }
}

/// What is wrong with the options of a list, if anything.
fn options_error(options: &[ListOption]) -> Option<&'static str> {
    let mut keys = BTreeSet::new();
    if options.is_empty() {
        Some("Add at least one option.")
    } else if options.iter().any(|option| id_error(&option.key).is_some()) {
        Some("Use lowercase letters, digits and underscores in the keys.")
    } else if options.iter().any(|option| option.label.trim().is_empty()) {
        Some("Enter a label for every option.")
    } else if !options.iter().all(|option| keys.insert(&option.key)) {
        Some("Every option needs its own key.")
    } else {
        None
    }
}

/// What is wrong with an ID, if anything.
pub fn id_error(id: &str) -> Option<&'static str> {
    let valid = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_';
    let wrong = id.is_empty() || !id.chars().all(valid);
    wrong.then_some("Use lowercase letters, digits and underscores.")
}

/// What is wrong with a path for content or a view, if anything.
///
/// `taken` holds the paths of the pages that modules add.
/// Why a preview address cannot be used. It has to be a web address that is
/// secure or on this computer, with `{token}` and at most `{path}` between
/// braces: anything else could make an editor's click go somewhere unexpected.
pub fn preview_url_error(url: &str) -> Option<&'static str> {
    if url.len() > 2000 {
        return Some("Use a shorter address.");
    }
    let rest = url
        .strip_prefix("https://")
        .map(|rest| (true, rest))
        .or_else(|| url.strip_prefix("http://").map(|rest| (false, rest)));
    let Some((secure, rest)) = rest else {
        return Some("Start with https://, or http://localhost for testing.");
    };
    let host = rest
        .split(['/', '?', '#', ':'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    // Whatever comes before the host would be a name and password.
    if host.is_empty()
        || rest
            .split(['/', '?', '#'])
            .next()
            .is_some_and(|part| part.contains('@'))
    {
        return Some("Enter a web address with a host.");
    }
    if !secure && !matches!(host.as_str(), "localhost" | "127.0.0.1") {
        return Some("Start with https://, or http://localhost for testing.");
    }
    if url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Some("Do not use spaces.");
    }
    // Nothing between braces may touch the host: `https://example.com{path}`
    // could become `example.com.evil.com`.
    if rest
        .split(['/', '?', '#'])
        .next()
        .is_some_and(|authority| authority.contains(['{', '}']))
    {
        return Some("Put a / after the host, before {token} and {path}.");
    }
    let mut left = url;
    let mut token = false;
    while let Some(start) = left.find(['{', '}']) {
        let tail = &left[start..];
        if let Some(after) = tail.strip_prefix("{token}") {
            token = true;
            left = after;
        } else if let Some(after) = tail.strip_prefix("{path}") {
            left = after;
        } else {
            return Some("Only {token} and {path} can go between braces.");
        }
    }
    if token {
        None
    } else {
        Some("Put {token} in the address.")
    }
}

pub fn path_error(path: &str, taken: &ReservedPaths) -> Option<&'static str> {
    if path == "/" {
        // It does start with a slash, so the front page is the reason.
        Some("This path is used by the site itself.")
    } else if !is_alias(path) {
        Some("Start with / and use lowercase letters, digits, hyphens and underscores.")
    } else if is_reserved(path) || taken.contains(path) {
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

    #[test]
    fn the_front_page_path_is_said_to_be_used_by_the_site() {
        let taken = ReservedPaths::default();
        assert_eq!(
            path_error("/", &taken),
            Some("This path is used by the site itself.")
        );
        assert!(
            path_error("about", &taken)
                .unwrap()
                .starts_with("Start with /")
        );
    }
}

#[cfg(test)]
mod preview_url_tests {
    use super::preview_url_error;

    #[test]
    fn addresses_for_previews_are_secure_or_local_and_only_use_known_placeholders() {
        for good in [
            "https://site.example/preview?token={token}",
            "https://site.example/{path}?t={token}",
            "http://localhost:5173/preview/{token}",
            "http://127.0.0.1:3000/p/{token}/{path}",
        ] {
            assert_eq!(preview_url_error(good), None, "{good}");
        }
        for bad in [
            "javascript:alert({token})",
            "http://site.example/{token}",
            "https://site.example/",
            "https://site.example/{token}/{other}",
            "https://site.example/{token",
            "ftp://site.example/{token}",
            "https://user:pw@site.example/{token}",
            "https://localhost@evil.example/{token}",
            "https://site.example/a b/{token}",
            "//site.example/{token}",
            "http://localhost.evil.example/{token}",
            "https://example.com{path}?t={token}",
            "https://example.com{token}/x",
            "https://example.com:{token}/x",
            "http://localhost{path}/{token}",
        ] {
            assert!(preview_url_error(bad).is_some(), "{bad}");
        }
    }
}
