//! Two-factor login: challenges, recovery codes and removing the second step.

use sha2::{Digest, Sha256};
use sqlx::PgPool;

use crate::{
    Result, User, UserId,
    user::{hash_token, new_token},
};

/// Minutes that someone has to enter a code after giving the password.
const CHALLENGE_MINUTES: i32 = 5;
/// Wrong codes allowed for one challenge. The person has to log in again after.
const CHALLENGE_ATTEMPTS: i32 = 5;
/// Recovery codes made at once.
pub const RECOVERY_CODES: usize = 10;
const RECOVERY_LENGTH: usize = 10;
// No letters that look like digits.
const RECOVERY_ALPHABET: &[u8] = b"abcdefghjkmnpqrstuvwxyz23456789";

/// Whether the person has confirmed an authenticator app, so that logging in
/// needs a code.
pub(crate) async fn is_enrolled(db: &PgPool, id: UserId) -> Result<bool> {
    Ok(sqlx::query_scalar!(
        r#"SELECT confirmed_at IS NOT NULL AS "confirmed!" FROM user_totp WHERE user_id = $1"#,
        id.0
    )
    .fetch_optional(db)
    .await?
    .unwrap_or(false))
}

/// Starts a challenge and returns its token.
pub(crate) async fn start_challenge(db: &PgPool, id: UserId) -> Result<String> {
    sqlx::query!("DELETE FROM login_challenge WHERE expires_at < now()")
        .execute(db)
        .await?;
    let token = new_token();
    sqlx::query!(
        "INSERT INTO login_challenge (token_hash, user_id, expires_at)
        VALUES ($1, $2, now() + make_interval(mins => $3))",
        hash_token(&token),
        id.0,
        CHALLENGE_MINUTES
    )
    .execute(db)
    .await?;
    Ok(token)
}

/// What a recovery code looks like once made, and as it is stored.
fn normalise(code: &str) -> String {
    code.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

fn hash_code(code: &str) -> Vec<u8> {
    Sha256::digest(normalise(code)).to_vec()
}

fn new_recovery_code() -> String {
    let mut code = String::with_capacity(RECOVERY_LENGTH + 1);
    for index in 0..RECOVERY_LENGTH {
        if index == RECOVERY_LENGTH / 2 {
            code.push('-');
        }
        let pick = rand::random::<u32>() as usize % RECOVERY_ALPHABET.len();
        code.push(char::from(RECOVERY_ALPHABET[pick]));
    }
    code
}

impl User {
    /// The person a challenge belongs to, if it is still open.
    pub async fn challenge_user(db: &PgPool, token: &str) -> Result<Option<UserId>> {
        Ok(sqlx::query_scalar!(
            "SELECT user_id FROM login_challenge
            WHERE token_hash = $1 AND expires_at > now() AND attempts < $2",
            hash_token(token),
            CHALLENGE_ATTEMPTS
        )
        .fetch_optional(db)
        .await?
        .map(UserId))
    }

    /// Counts a wrong code against a challenge. After a few, it ends.
    pub async fn fail_challenge(db: &PgPool, token: &str) -> Result<()> {
        sqlx::query!(
            "UPDATE login_challenge SET attempts = attempts + 1 WHERE token_hash = $1",
            hash_token(token)
        )
        .execute(db)
        .await?;
        sqlx::query!(
            "DELETE FROM login_challenge WHERE token_hash = $1 AND attempts >= $2",
            hash_token(token),
            CHALLENGE_ATTEMPTS
        )
        .execute(db)
        .await?;
        Ok(())
    }

    /// Ends a challenge and starts the session it was for, once, so that a
    /// code cannot be answered twice. `None` if it was already used or ended.
    pub async fn finish_challenge(db: &PgPool, token: &str) -> Result<Option<String>> {
        let user = sqlx::query_scalar!(
            "DELETE FROM login_challenge WHERE token_hash = $1 AND expires_at > now()
            RETURNING user_id",
            hash_token(token)
        )
        .fetch_optional(db)
        .await?;
        match user {
            Some(id) => Ok(Some(Self::start_session(db, UserId(id), false).await?)),
            None => Ok(None),
        }
    }

    /// Whether logging in as this person needs a code.
    pub async fn has_two_factor(db: &PgPool, id: UserId) -> Result<bool> {
        is_enrolled(db, id).await
    }

    /// Makes new recovery codes in place of any older ones, and returns them.
    /// They are shown once; only hashes are kept.
    pub async fn new_recovery_codes(db: &PgPool, id: UserId) -> Result<Vec<String>> {
        let codes: Vec<String> = (0..RECOVERY_CODES).map(|_| new_recovery_code()).collect();
        let mut tx = db.begin().await?;
        sqlx::query!("DELETE FROM recovery_code WHERE user_id = $1", id.0)
            .execute(&mut *tx)
            .await?;
        for code in &codes {
            sqlx::query!(
                "INSERT INTO recovery_code (user_id, code_hash) VALUES ($1, $2)
                ON CONFLICT DO NOTHING",
                id.0,
                hash_code(code)
            )
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(codes)
    }

    /// How many recovery codes are left.
    pub async fn recovery_codes_left(db: &PgPool, id: UserId) -> Result<i64> {
        Ok(sqlx::query_scalar!(
            r#"SELECT count(*) AS "count!" FROM recovery_code WHERE user_id = $1 AND used_at IS NULL"#,
            id.0
        )
        .fetch_one(db)
        .await?)
    }

    /// Uses a recovery code. It works once.
    pub async fn use_recovery_code(db: &PgPool, id: UserId, code: &str) -> Result<bool> {
        Ok(sqlx::query!(
            "UPDATE recovery_code SET used_at = now()
            WHERE user_id = $1 AND code_hash = $2 AND used_at IS NULL",
            id.0,
            hash_code(code)
        )
        .execute(db)
        .await?
        .rows_affected()
            == 1)
    }

    /// Removes the second step: the authenticator app, the recovery codes
    /// and any code that is being asked for. Does not end sessions.
    pub async fn remove_two_factor(db: &PgPool, id: UserId) -> Result<()> {
        let mut tx = db.begin().await?;
        sqlx::query!("DELETE FROM user_totp WHERE user_id = $1", id.0)
            .execute(&mut *tx)
            .await?;
        sqlx::query!("DELETE FROM recovery_code WHERE user_id = $1", id.0)
            .execute(&mut *tx)
            .await?;
        sqlx::query!("DELETE FROM login_challenge WHERE user_id = $1", id.0)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recovery_codes_ignore_case_dashes_and_spaces() {
        assert_eq!(hash_code("ABCDE-fghjk"), hash_code(" abcde fghjk"));
        assert_ne!(hash_code("abcde-fghjk"), hash_code("abcde-fghjm"));
    }

    #[test]
    fn recovery_codes_have_ten_characters() {
        let code = new_recovery_code();
        assert_eq!(normalise(&code).len(), RECOVERY_LENGTH);
        assert_eq!(code.matches('-').count(), 1);
    }
}
