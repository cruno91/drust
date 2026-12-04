use serde::{Deserialize, Serialize};

/// Where a version of a node is on its way to being published.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(type_name = "text", rename_all = "snake_case")]
pub enum State {
    Draft,
    /// Waiting for someone to check it.
    Review,
    Published,
    /// Taken offline.
    Archived,
}
