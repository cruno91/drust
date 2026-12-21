use std::path::PathBuf;

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("could not read or write {0}")]
    File(PathBuf, #[source] std::io::Error),
    #[error("{0} is not valid JSON")]
    Json(PathBuf, #[source] serde_json::Error),
    #[error(transparent)]
    Entity(#[from] rustpal_entity::Error),
    #[error(transparent)]
    Auth(#[from] rustpal_auth::Error),
    #[error(transparent)]
    Module(#[from] rustpal_extend::Error),
    #[error("database query failed")]
    Database(#[from] sqlx::Error),
}
