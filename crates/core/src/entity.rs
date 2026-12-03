use std::fmt;

use serde::{Deserialize, Serialize};

use crate::FieldValue;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct EntityId(pub i64);

impl fmt::Display for EntityId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// A piece of structured content, such as a node or a taxonomy term.
pub trait Entity: Send + Sync {
    /// `None` until the entity is first saved.
    fn id(&self) -> Option<EntityId>;
    fn entity_type(&self) -> &str;
    /// The content type, vocabulary or similar that decides which fields exist.
    fn bundle(&self) -> &str;
    fn label(&self) -> &str;
    /// All values of a field. Empty if the field is unset or does not exist.
    fn field(&self, name: &str) -> &[FieldValue];

    /// The tag to invalidate when this entity changes, such as `node:5`.
    fn cache_tag(&self) -> Option<String> {
        self.id().map(|id| format!("{}:{id}", self.entity_type()))
    }
}
