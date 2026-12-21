//! Housekeeping for accounts.

use std::{sync::Arc, time::Duration};

use async_trait::async_trait;
use rustpal_system::{Result, ScheduledTask};
use sqlx::PgPool;

/// How long someone has to confirm their address before the account goes.
const UNCONFIRMED_DAYS: f64 = 7.0;

struct DeleteStale(PgPool);

#[async_trait]
impl ScheduledTask for DeleteStale {
    fn name(&self) -> &str {
        "delete unconfirmed accounts and old links"
    }

    fn every(&self) -> Duration {
        Duration::from_secs(60 * 60 * 24)
    }

    async fn run(&self) -> Result<()> {
        // Accounts nobody confirmed have no password and no content.
        sqlx::query!(
            "DELETE FROM users
            WHERE signup = 'unverified' AND created_at < now() - $1 * interval '1 day'",
            UNCONFIRMED_DAYS
        )
        .execute(&self.0)
        .await?;
        sqlx::query!("DELETE FROM account_links WHERE expires_at < now()")
            .execute(&self.0)
            .await?;
        Ok(())
    }
}

/// The scheduled tasks that accounts need.
pub fn account_tasks(db: &PgPool) -> Vec<Arc<dyn ScheduledTask>> {
    vec![Arc::new(DeleteStale(db.clone()))]
}
