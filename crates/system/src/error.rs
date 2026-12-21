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

/// The error and what caused it, for people who need to find the real problem.
pub(crate) fn describe(error: &dyn std::error::Error) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        text = format!("{text}: {cause}");
        source = cause.source();
    }
    text
}
