use std::collections::BTreeMap;

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// What is wrong, by form field.
    #[error("{}", .0.values().cloned().collect::<Vec<_>>().join(" "))]
    Invalid(BTreeMap<String, String>),
    #[error("This content type does not exist.")]
    UnknownType(String),
    #[error("You do not have access to this.")]
    Denied,
    #[error("This content no longer exists.")]
    NotFound,
    #[error("Someone else has changed this content since you opened it.")]
    Conflict,
    #[error(transparent)]
    Core(#[from] rustpal_core::Error),
    #[error("database query failed")]
    Database(#[from] sqlx::Error),
}

impl Error {
    /// One thing that is wrong.
    pub fn invalid(field: &str, message: impl Into<String>) -> Self {
        Self::Invalid(BTreeMap::from([(field.to_owned(), message.into())]))
    }
}
