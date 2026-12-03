pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("plugin `{0}` is already registered")]
    DuplicatePlugin(String),
    #[error("invalid field value: {0}")]
    InvalidField(String),
    #[error("event listener failed")]
    Listener(#[source] Box<dyn std::error::Error + Send + Sync>),
    #[error("could not serialize page props")]
    Render(#[from] serde_json::Error),
}
