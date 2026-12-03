//! Database connection and schema.

use sqlx::{PgPool, migrate::Migrator, postgres::PgPoolOptions};

/// The schema for every Rustpal crate.
pub static MIGRATOR: Migrator = sqlx::migrate!();

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("could not connect to the database")]
    Connect(#[source] sqlx::Error),
    #[error("could not update the database schema")]
    Migrate(#[from] sqlx::migrate::MigrateError),
}

/// Connects to the database and brings its schema up to date.
pub async fn connect(url: &str) -> Result<PgPool, Error> {
    let pool = PgPoolOptions::new()
        .connect(url)
        .await
        .map_err(Error::Connect)?;
    MIGRATOR.run(&pool).await?;
    Ok(pool)
}
