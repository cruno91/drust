use std::collections::BTreeMap;

use rustpal_auth::UserId;
use rustpal_core::{Entity, EntityId, FieldValue};

use crate::State;

/// Cache tag for anything that lists nodes.
pub const NODE_LIST_TAG: &str = "node_list";

/// Field values by field name.
pub type Fields = BTreeMap<String, Vec<FieldValue>>;

/// A version of a node that waits beside the live one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaitingDraft {
    pub revision: i64,
    pub state: State,
    /// Whether visitors can see it, which its workflow decides.
    pub published: bool,
}

/// A piece of content, such as an article.
#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    /// `None` until first saved.
    pub id: Option<EntityId>,
    /// The revision this was loaded from.
    pub revision: Option<i64>,
    pub content_type: String,
    pub title: String,
    pub state: State,
    /// Whether visitors can see this version. Saving works this out from the
    /// workflow; it is only read from here once the node is loaded.
    pub published: bool,
    /// A newer version that is not live yet.
    pub draft: Option<WaitingDraft>,
    pub owner: Option<UserId>,
    /// Path the node is shown at, such as `/about`.
    pub alias: Option<String>,
    pub fields: Fields,
    /// Unix time of the first save.
    pub created: Option<i64>,
}

impl Node {
    pub fn new(content_type: impl Into<String>, owner: Option<UserId>) -> Self {
        Self {
            id: None,
            revision: None,
            content_type: content_type.into(),
            title: String::new(),
            state: State::draft(),
            published: false,
            draft: None,
            owner,
            alias: None,
            fields: Fields::new(),
            created: None,
        }
    }
}

impl Node {
    pub fn is_published(&self) -> bool {
        self.published
    }

    /// Where the node is shown.
    pub fn url(&self) -> String {
        match (&self.alias, self.id) {
            (Some(alias), _) => alias.clone(),
            (None, Some(id)) => format!("/node/{id}"),
            (None, None) => "/".to_owned(),
        }
    }
}

impl Entity for Node {
    fn id(&self) -> Option<EntityId> {
        self.id
    }
    fn entity_type(&self) -> &str {
        "node"
    }
    fn bundle(&self) -> &str {
        &self.content_type
    }
    fn label(&self) -> &str {
        &self.title
    }
    fn field(&self, name: &str) -> &[FieldValue] {
        self.fields.get(name).map(Vec::as_slice).unwrap_or_default()
    }
}
