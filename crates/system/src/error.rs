pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("database query failed")]
    Database(#[from] sqlx::Error),
    #[error("could not process JSON")]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Core(#[from] rustpal_core::Error),
}
