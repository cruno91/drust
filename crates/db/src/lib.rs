//! Database connection and schema.

use sqlx::{PgPool, migrate::Migrator, postgres::PgPoolOptions};

/// The schema for every drust crate.
pub static MIGRATOR: Migrator = sqlx::migrate!();

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("could not connect to the database")]
    Connect(#[source] sqlx::Error),
    #[error("could not update the database schema")]
    Migrate(#[from] sqlx::migrate::MigrateError),
}

/// Connects to the database. It does not change the schema: `drust upgrade`
/// does that, through [`migrate`].
pub async fn connect(url: &str) -> Result<PgPool, Error> {
    PgPoolOptions::new()
        .connect(url)
        .await
        .map_err(Error::Connect)
}

/// Brings drust's own schema up to date.
pub async fn migrate(db: &PgPool) -> Result<(), Error> {
    MIGRATOR.run(db).await?;
    Ok(())
}
