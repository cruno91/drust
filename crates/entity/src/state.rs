use std::fmt;

use serde::{Deserialize, Serialize};

/// Where a version of a node is on its way to being published: the ID of one
/// of the states of the content type's workflow. Content types without a
/// workflow only use `draft` and `published`.
#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, sqlx::Type,
)]
#[serde(transparent)]
#[sqlx(transparent)]
pub struct State(String);

impl State {
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    pub fn draft() -> Self {
        Self::new("draft")
    }

    pub fn published() -> Self {
        Self::new("published")
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for State {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl PartialEq<str> for State {
    fn eq(&self, other: &str) -> bool {
        self.0 == other
    }
}
