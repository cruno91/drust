use sqlx::PgPool;

use crate::{
    Error, Result, User, UserId,
    user::{hash_token, load_roles, new_token},
};

/// Makes tokens easy to recognize, also for tools that look for leaked secrets.
const PREFIX: &str = "rustpal_";

/// How long a token can work, in days.
pub const TOKEN_DAYS: [i32; 3] = [30, 90, 365];

/// Lets a program act as a user. The token itself is not stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiToken {
    pub id: i64,
    pub name: String,
    /// Whether it cannot change anything.
    pub read_only: bool,
    /// Unix time.
    pub expires: i64,
    /// Unix time, to the hour.
    pub last_used: Option<i64>,
}

impl ApiToken {
    /// Returns the token, which cannot be seen again later.
    pub async fn create(
        db: &PgPool,
        user: UserId,
        name: &str,
        read_only: bool,
        days: i32,
    ) -> Result<String> {
        let name = name.trim();
        if name.is_empty() {
            return Err(Error::EmptyName);
        }
        if !TOKEN_DAYS.contains(&days) {
            return Err(Error::TokenLifetime);
        }
        let token = format!("{PREFIX}{}", new_token());
        sqlx::query!(
            "INSERT INTO api_token (user_id, name, token_hash, read_only, expires_at)
            VALUES ($1, $2, $3, $4, now() + make_interval(days => $5))",
            user.0,
            name,
            hash_token(&token),
            read_only,
            days
        )
        .execute(db)
        .await?;
        Ok(token)
    }

    pub async fn list(db: &PgPool, user: UserId) -> Result<Vec<Self>> {
        let tokens = sqlx::query_as!(
            Self,
            r#"SELECT id, name, read_only,
                extract(epoch FROM expires_at)::bigint AS "expires!",
                extract(epoch FROM last_used_at)::bigint AS last_used
            FROM api_token WHERE user_id = $1 ORDER BY id DESC"#,
            user.0
        )
        .fetch_all(db)
        .await?;
        Ok(tokens)
    }

    /// Stops one of the user's tokens from working.
    pub async fn delete(db: &PgPool, user: UserId, id: i64) -> Result<()> {
        sqlx::query!(
            "DELETE FROM api_token WHERE id = $1 AND user_id = $2",
            id,
            user.0
        )
        .execute(db)
        .await?;
        Ok(())
    }

    /// The user a token belongs to and whether it can only read, or `None` if
    /// it does not work.
    pub async fn authenticate(db: &PgPool, token: &str) -> Result<Option<(User, bool)>> {
        let row = sqlx::query!(
            "SELECT api_token.id, user_id, users.name, read_only FROM api_token
            JOIN users ON users.id = user_id
            WHERE token_hash = $1 AND expires_at > now() AND active",
            hash_token(token)
        )
        .fetch_optional(db)
        .await?;
        let Some(row) = row else { return Ok(None) };
        sqlx::query!(
            "UPDATE api_token SET last_used_at = date_trunc('hour', now())
            WHERE id = $1 AND last_used_at IS DISTINCT FROM date_trunc('hour', now())",
            row.id
        )
        .execute(db)
        .await?;
        let user = load_roles(db, UserId(row.user_id), row.name).await?;
        Ok(Some((user, row.read_only)))
    }
}
