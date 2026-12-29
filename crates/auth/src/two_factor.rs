//! Two-factor login: challenges, recovery codes and removing the second step.

use std::{net::IpAddr, time::SystemTime};

use rustpal_core::SecretKey;
use sha2::{Digest, Sha256};
use sqlx::PgPool;

use crate::{
    Error, Result, User, UserId, login_limit, totp,
    user::{hash_token, new_token, verify_password},
};

/// The purpose that the secrets are sealed for.
const PURPOSE: &str = "totp";

/// Minutes that someone has to enter a code after giving the password.
const CHALLENGE_MINUTES: i32 = 5;
/// Wrong codes allowed for one challenge. The person has to log in again after.
const CHALLENGE_ATTEMPTS: i32 = 5;
/// Wrong codes allowed for one account in 15 minutes, from every address together.
const ACCOUNT_FAILURES: i64 = 10;
/// Recovery codes made at once.
pub const RECOVERY_CODES: usize = 10;
const RECOVERY_LENGTH: usize = 16;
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
        if index > 0 && index % 4 == 0 {
            code.push('-');
        }
        let pick = rand::random::<u32>() as usize % RECOVERY_ALPHABET.len();
        code.push(char::from(RECOVERY_ALPHABET[pick]));
    }
    code
}

fn now_step() -> u64 {
    let seconds = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |time| time.as_secs());
    totp::step_at(seconds)
}

/// Wrong codes for an account in the last 15 minutes.
async fn recent_failures(db: &PgPool, id: UserId) -> Result<i64> {
    Ok(sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!" FROM code_failure
        WHERE user_id = $1 AND failed_at > now() - interval '15 minutes'"#,
        id.0
    )
    .fetch_one(db)
    .await?)
}

/// Counts a try before it is checked, so that many tries at once are all
/// counted. Refused tries do not count, so waiting is enough.
async fn start_failure(db: &PgPool, id: UserId) -> Result<i64> {
    sqlx::query!("DELETE FROM code_failure WHERE failed_at < now() - interval '1 hour'")
        .execute(db)
        .await?;
    let row = sqlx::query_scalar!(
        "INSERT INTO code_failure (user_id) VALUES ($1) RETURNING id",
        id.0
    )
    .fetch_one(db)
    .await?;
    if recent_failures(db, id).await? > ACCOUNT_FAILURES {
        sqlx::query!("DELETE FROM code_failure WHERE id = $1", row)
            .execute(db)
            .await?;
        return Err(Error::TooManyAttempts);
    }
    Ok(row)
}

impl User {
    /// Starts setting up an authenticator app, after checking the password,
    /// and returns the secret to show once, as bytes. Starting again before
    /// confirming replaces the secret. The password is asked so that someone
    /// who only holds a stolen session cannot set up an app of their own.
    pub async fn start_two_factor(
        db: &PgPool,
        key: &SecretKey,
        id: UserId,
        password: &str,
        address: IpAddr,
    ) -> Result<Vec<u8>> {
        let name = format!("setup:{}", id.0);
        login_limit::start(db, &name, address).await?;
        let hash = sqlx::query_scalar!("SELECT password_hash FROM users WHERE id = $1", id.0)
            .fetch_one(db)
            .await?;
        if !verify_password(password.to_owned(), hash).await? {
            return Err(Error::WrongPassword);
        }
        login_limit::clear(db, &name, address).await?;
        if is_enrolled(db, id).await? {
            return Err(Error::TwoFactorSet);
        }
        let secret = totp::new_secret();
        sqlx::query!(
            "INSERT INTO user_totp (user_id, secret) VALUES ($1, $2)
            ON CONFLICT (user_id) DO UPDATE SET secret = $2, last_step = 0
            WHERE user_totp.confirmed_at IS NULL",
            id.0,
            key.seal(PURPOSE, &secret)?
        )
        .execute(db)
        .await?;
        Ok(secret)
    }

    /// The secret of an app that is being set up and not yet confirmed.
    pub async fn pending_two_factor(
        db: &PgPool,
        key: &SecretKey,
        id: UserId,
    ) -> Result<Option<Vec<u8>>> {
        let sealed = sqlx::query_scalar!(
            "SELECT secret FROM user_totp WHERE user_id = $1 AND confirmed_at IS NULL",
            id.0
        )
        .fetch_optional(db)
        .await?;
        Ok(sealed
            .map(|sealed| key.open(PURPOSE, &sealed))
            .transpose()?)
    }

    /// Finishes setting up, if `code` is right for the pending secret. Returns
    /// the recovery codes, to be shown once. A wrong code is `None`.
    pub async fn confirm_two_factor(
        db: &PgPool,
        key: &SecretKey,
        id: UserId,
        code: &str,
        address: IpAddr,
    ) -> Result<Option<Vec<String>>> {
        login_limit::start(db, &format!("totp:{}", id.0), address).await?;
        let Some(secret) = Self::pending_two_factor(db, key, id).await? else {
            return Ok(None);
        };
        let Some(step) = totp::check(&secret, code, now_step(), 0) else {
            return Ok(None);
        };
        let confirmed = sqlx::query!(
            "UPDATE user_totp SET confirmed_at = now(), last_step = $2
            WHERE user_id = $1 AND confirmed_at IS NULL",
            id.0,
            i64::try_from(step).unwrap_or(i64::MAX)
        )
        .execute(db)
        .await?
        .rows_affected();
        if confirmed != 1 {
            return Ok(None);
        }
        login_limit::clear(db, &format!("totp:{}", id.0), address).await?;
        Ok(Some(Self::new_recovery_codes(db, id).await?))
    }

    /// Whether `entered` is a current code from their app, or an unused
    /// recovery code (which is then used up). Recovery codes need no key, so
    /// they still work on a site that lost its `SECRET_KEY`.
    ///
    /// Two limits apply, and fail with `TooManyAttempts`: one for each
    /// address, and one for the account from every address together, so that
    /// guesses spread over many addresses are stopped too. Only wrong codes
    /// stay counted: a right one clears what it added.
    pub async fn check_second_step(
        db: &PgPool,
        key: Option<&SecretKey>,
        id: UserId,
        entered: &str,
        address: IpAddr,
    ) -> Result<bool> {
        let name = format!("totp:{}", id.0);
        login_limit::start(db, &name, address).await?;
        let failure = start_failure(db, id).await?;
        let right = Self::second_step_matches(db, key, id, entered).await?;
        if right {
            sqlx::query!("DELETE FROM code_failure WHERE id = $1", failure)
                .execute(db)
                .await?;
            login_limit::clear(db, &name, address).await?;
        }
        Ok(right)
    }

    async fn second_step_matches(
        db: &PgPool,
        key: Option<&SecretKey>,
        id: UserId,
        entered: &str,
    ) -> Result<bool> {
        let row = sqlx::query!(
            "SELECT secret, last_step FROM user_totp WHERE user_id = $1 AND confirmed_at IS NOT NULL",
            id.0
        )
        .fetch_optional(db)
        .await?;
        let Some(row) = row else {
            return Ok(false);
        };
        if let Some(key) = key {
            let secret = key.open(PURPOSE, &row.secret)?;
            let last = u64::try_from(row.last_step).unwrap_or(0);
            if let Some(step) = totp::check(&secret, entered, now_step(), last) {
                // Only one of two requests with the same code gets to move
                // the step forward.
                let moved = sqlx::query!(
                    "UPDATE user_totp SET last_step = $2 WHERE user_id = $1 AND last_step < $2",
                    id.0,
                    i64::try_from(step).unwrap_or(i64::MAX)
                )
                .execute(db)
                .await?
                .rows_affected();
                return Ok(moved == 1);
            }
        }
        Self::use_recovery_code(db, id, entered).await
    }

    /// Whether wrong codes have shut the account out of the code step for
    /// now. The password step refuses to start a challenge then, too.
    pub async fn second_step_locked(db: &PgPool, id: UserId) -> Result<bool> {
        Ok(recent_failures(db, id).await? >= ACCOUNT_FAILURES)
    }

    /// Turns two-factor login off for themselves, after checking the password
    /// and a code.
    pub async fn disable_two_factor(
        db: &PgPool,
        key: &SecretKey,
        id: UserId,
        password: &str,
        code: &str,
        address: IpAddr,
    ) -> Result<()> {
        Self::confirm_password(db, id, password).await?;
        if !Self::check_second_step(db, Some(key), id, code, address).await? {
            return Err(Error::WrongCode);
        }
        Self::remove_two_factor(db, id).await
    }

    async fn confirm_password(db: &PgPool, id: UserId, password: &str) -> Result<()> {
        let hash = sqlx::query_scalar!("SELECT password_hash FROM users WHERE id = $1", id.0)
            .fetch_one(db)
            .await?;
        if verify_password(password.to_owned(), hash).await? {
            Ok(())
        } else {
            Err(Error::WrongPassword)
        }
    }

    /// Replaces the recovery codes, after checking the password and a code.
    pub async fn renew_recovery_codes(
        db: &PgPool,
        key: &SecretKey,
        id: UserId,
        password: &str,
        code: &str,
        address: IpAddr,
    ) -> Result<Vec<String>> {
        Self::confirm_password(db, id, password).await?;
        if !Self::check_second_step(db, Some(key), id, code, address).await? {
            return Err(Error::WrongCode);
        }
        Self::new_recovery_codes(db, id).await
    }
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
    fn recovery_codes_have_sixteen_characters_in_four_groups() {
        let code = new_recovery_code();
        assert_eq!(normalise(&code).len(), RECOVERY_LENGTH);
        assert_eq!(code.matches('-').count(), 3);
    }
}
