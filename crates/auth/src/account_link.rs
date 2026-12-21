use sqlx::PgPool;

use crate::{
    Result, UserId,
    user::{hash_token, new_token},
};

/// What a link in an email is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    Reset,
    Verify,
}

impl Purpose {
    fn name(self) -> &'static str {
        match self {
            Self::Reset => "reset",
            Self::Verify => "verify",
        }
    }

    /// How long the link works, in hours.
    fn hours(self) -> i32 {
        match self {
            Self::Reset => 1,
            Self::Verify => 24,
        }
    }
}

/// What came of following a verification link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verified {
    /// The account can be used now.
    Active,
    /// An administrator has to approve it first.
    AwaitingApproval,
    /// The link was wrong, expired or used already.
    Invalid,
}

/// A single-use link that is sent by email. Only a hash of its token is
/// stored.
pub struct AccountLink;

impl AccountLink {
    /// Returns the token to put in the link.
    pub async fn create(db: &PgPool, user: UserId, purpose: Purpose) -> Result<String> {
        let token = new_token();
        sqlx::query!("DELETE FROM account_links WHERE expires_at < now()")
            .execute(db)
            .await?;
        sqlx::query!(
            "INSERT INTO account_links (token_hash, user_id, purpose, expires_at)
            VALUES ($1, $2, $3, now() + make_interval(hours => $4))",
            hash_token(&token),
            user.0,
            purpose.name(),
            purpose.hours()
        )
        .execute(db)
        .await?;
        Ok(token)
    }

    /// Uses up the link, and returns whose it is. A link works only once, and
    /// not after it expired.
    pub async fn redeem(db: &PgPool, token: &str, purpose: Purpose) -> Result<Option<UserId>> {
        let user = sqlx::query_scalar!(
            "DELETE FROM account_links
            WHERE token_hash = $1 AND purpose = $2 AND expires_at > now()
            RETURNING user_id",
            hash_token(token),
            purpose.name()
        )
        .fetch_optional(db)
        .await?;
        Ok(user.map(UserId))
    }

    /// Looks at a link without using it up.
    pub async fn check(db: &PgPool, token: &str, purpose: Purpose) -> Result<bool> {
        let found = sqlx::query_scalar!(
            r#"SELECT EXISTS (
                SELECT 1 FROM account_links
                WHERE token_hash = $1 AND purpose = $2 AND expires_at > now()
            ) AS "found!""#,
            hash_token(token),
            purpose.name()
        )
        .fetch_one(db)
        .await?;
        Ok(found)
    }
}
