use std::net::IpAddr;

use argon2::{
    Argon2,
    password_hash::{PasswordHasher, PasswordVerifier},
};
use sha2::{Digest, Sha256};
use sqlx::{PgConnection, PgPool};

use crate::{
    Account, AccountLink, Error, Purpose, Result, RoleId, UserId, account_link::Verified,
    login_limit,
};

const MIN_PASSWORD_LENGTH: usize = 8;
const MAX_EMAIL_LENGTH: usize = 254;

/// A logged-in user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct User {
    pub name: String,
    pub account: Account,
}

/// A user as shown to administrators.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserSummary {
    pub id: UserId,
    pub name: String,
    pub email: Option<String>,
    pub active: bool,
    /// Registered themselves, confirmed their email address, and wait for an
    /// administrator to approve them.
    pub awaiting_approval: bool,
    pub roles: Vec<RoleId>,
}

/// What it takes to add a user.
pub struct NewUser<'a> {
    pub name: &'a str,
    pub email: Option<&'a str>,
    pub password: &'a str,
    pub roles: &'a [RoleId],
    pub active: bool,
    /// Whether the person still has to confirm their email address.
    pub unverified: bool,
}

impl User {
    pub async fn create(
        db: &PgPool,
        name: &str,
        password: &str,
        roles: &[RoleId],
    ) -> Result<UserId> {
        Self::create_with(
            db,
            NewUser {
                name,
                email: None,
                password,
                roles,
                active: true,
                unverified: false,
            },
        )
        .await
    }

    pub async fn create_with(db: &PgPool, user: NewUser<'_>) -> Result<UserId> {
        if user.password.chars().count() < MIN_PASSWORD_LENGTH {
            return Err(Error::ShortPassword(MIN_PASSWORD_LENGTH));
        }
        let name = user.name.trim();
        if name.is_empty() {
            return Err(Error::EmptyName);
        }
        if name.contains('@') {
            return Err(Error::InvalidName);
        }
        let email = clean_email(user.email)?;
        let hash = hash_password(user.password.to_owned()).await?;
        let signup = user.unverified.then_some("unverified");

        let mut tx = db.begin().await?;
        let id = sqlx::query_scalar!(
            "INSERT INTO users (name, email, password_hash, active, signup)
            VALUES ($1, $2, $3, $4, $5) RETURNING id",
            name,
            email,
            hash,
            user.active,
            signup
        )
        .fetch_one(&mut *tx)
        .await
        .map_err(|error| unique_error(error, name, email.as_deref()))?;
        set_roles(&mut tx, id, user.roles).await?;
        tx.commit().await?;
        Ok(UserId(id))
    }

    /// Starts a session and returns its token, or `None` if the name or
    /// password is wrong or the user is blocked.
    pub async fn log_in(
        db: &PgPool,
        name: &str,
        password: &str,
        address: IpAddr,
    ) -> Result<Option<String>> {
        let name = name.trim();
        login_limit::start(db, name, address).await?;
        let user = sqlx::query!(
            "SELECT id, password_hash FROM users
            WHERE (lower(name) = lower($1) OR lower(email) = lower($1)) AND active",
            name
        )
        .fetch_optional(db)
        .await?;

        let Some(user) = user else {
            // Take as long as a wrong password would, so that response times do
            // not reveal which names exist.
            hash_password(password.to_owned()).await?;
            return Ok(None);
        };
        if !verify_password(password.to_owned(), user.password_hash).await? {
            return Ok(None);
        }

        login_limit::clear(db, name, address).await?;
        let token = new_token();
        sqlx::query!("DELETE FROM sessions WHERE expires_at < now()")
            .execute(db)
            .await?;
        sqlx::query!(
            "INSERT INTO sessions (token_hash, user_id, expires_at)
            VALUES ($1, $2, now() + interval '14 days')",
            hash_token(&token),
            user.id
        )
        .execute(db)
        .await?;
        Ok(Some(token))
    }

    /// The user a session belongs to, or `None` if it is no longer valid.
    pub async fn from_session(db: &PgPool, token: &str) -> Result<Option<Self>> {
        let row = sqlx::query!(
            "SELECT users.id, name FROM sessions JOIN users ON users.id = user_id
            WHERE token_hash = $1 AND expires_at > now() AND active",
            hash_token(token)
        )
        .fetch_optional(db)
        .await?;
        match row {
            Some(row) => Ok(Some(load_roles(db, UserId(row.id), row.name).await?)),
            None => Ok(None),
        }
    }

    /// All users by name.
    pub async fn list(db: &PgPool) -> Result<Vec<UserSummary>> {
        let rows = sqlx::query!(
            r#"SELECT id, name, email, active, coalesce(signup = 'pending', false) AS "awaiting_approval!",
                ARRAY(SELECT role_id FROM user_roles WHERE user_id = users.id) AS "roles!"
            FROM users ORDER BY lower(name)"#
        )
        .fetch_all(db)
        .await?;
        rows.into_iter()
            .map(|row| {
                Ok(UserSummary {
                    id: UserId(row.id),
                    name: row.name,
                    email: row.email,
                    active: row.active,
                    awaiting_approval: row.awaiting_approval,
                    roles: row
                        .roles
                        .into_iter()
                        .map(RoleId::new)
                        .collect::<Result<_>>()?,
                })
            })
            .collect()
    }

    /// Checks that a password is long enough.
    pub fn check_password(password: &str) -> Result<()> {
        if password.chars().count() < MIN_PASSWORD_LENGTH {
            return Err(Error::ShortPassword(MIN_PASSWORD_LENGTH));
        }
        Ok(())
    }

    /// Counts something that visitors can do, such as registering, against a
    /// limit for their network. Refuses it if there have been too many. The
    /// count is never cleared.
    pub async fn limit(db: &PgPool, key: &str, address: IpAddr) -> Result<()> {
        login_limit::start(db, key, address).await
    }

    /// Blocks or unblocks someone. Unblocking also approves them.
    pub async fn set_active(db: &PgPool, id: UserId, active: bool) -> Result<()> {
        sqlx::query!(
            "UPDATE users SET active = $2, signup = CASE WHEN $2 THEN NULL ELSE signup END
            WHERE id = $1",
            id.0,
            active
        )
        .execute(db)
        .await?;
        Ok(())
    }

    /// Their email address and profile fields.
    pub async fn profile(db: &PgPool, id: UserId) -> Result<(Option<String>, serde_json::Value)> {
        let row = sqlx::query!(
            r#"SELECT email, fields AS "fields: serde_json::Value" FROM users WHERE id = $1"#,
            id.0
        )
        .fetch_one(db)
        .await?;
        Ok((row.email, row.fields))
    }

    /// Changes the email address. `None` or an empty one removes it.
    pub async fn set_email(db: &PgPool, id: UserId, email: Option<&str>) -> Result<()> {
        let email = clean_email(email)?;
        sqlx::query!("UPDATE users SET email = $2 WHERE id = $1", id.0, email)
            .execute(db)
            .await
            .map_err(|error| unique_error(error, "", email.as_deref()))?;
        Ok(())
    }

    pub async fn set_fields(db: &PgPool, id: UserId, fields: &serde_json::Value) -> Result<()> {
        sqlx::query!("UPDATE users SET fields = $2 WHERE id = $1", id.0, fields)
            .execute(db)
            .await?;
        Ok(())
    }

    /// Changes the password after checking the current one, and ends every
    /// session but the one with the token `keep_session`.
    pub async fn change_password(
        db: &PgPool,
        id: UserId,
        current: &str,
        new: &str,
        keep_session: &str,
    ) -> Result<()> {
        if new.chars().count() < MIN_PASSWORD_LENGTH {
            return Err(Error::ShortPassword(MIN_PASSWORD_LENGTH));
        }
        let hash = sqlx::query_scalar!("SELECT password_hash FROM users WHERE id = $1", id.0)
            .fetch_one(db)
            .await?;
        if !verify_password(current.to_owned(), hash).await? {
            return Err(Error::WrongPassword);
        }
        let hash = hash_password(new.to_owned()).await?;
        let mut tx = db.begin().await?;
        sqlx::query!(
            "UPDATE users SET password_hash = $2 WHERE id = $1",
            id.0,
            hash
        )
        .execute(&mut *tx)
        .await?;
        sqlx::query!(
            "DELETE FROM sessions WHERE user_id = $1 AND token_hash <> $2",
            id.0,
            hash_token(keep_session)
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Sets a new password without asking for the old one, for someone who
    /// followed a reset link. Ends all their sessions and forgets any other
    /// reset links.
    pub async fn reset_password(db: &PgPool, id: UserId, new: &str) -> Result<()> {
        if new.chars().count() < MIN_PASSWORD_LENGTH {
            return Err(Error::ShortPassword(MIN_PASSWORD_LENGTH));
        }
        let hash = hash_password(new.to_owned()).await?;
        let mut tx = db.begin().await?;
        sqlx::query!(
            "UPDATE users SET password_hash = $2 WHERE id = $1",
            id.0,
            hash
        )
        .execute(&mut *tx)
        .await?;
        sqlx::query!("DELETE FROM sessions WHERE user_id = $1", id.0)
            .execute(&mut *tx)
            .await?;
        sqlx::query!(
            "DELETE FROM account_links WHERE user_id = $1 AND purpose = 'reset'",
            id.0
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Starts a password reset for the account with this email address, if
    /// there is an active one. Returns where to send the link and the link's
    /// token. Counts against the limit for `address` whether or not the account
    /// exists, and the count is never cleared, so that this cannot be used to
    /// flood someone with email.
    pub async fn start_reset(
        db: &PgPool,
        email: &str,
        address: IpAddr,
    ) -> Result<Option<(String, String)>> {
        let email = email.trim();
        login_limit::start(db, &format!("reset:{email}"), address).await?;
        let user = sqlx::query!(
            "SELECT id, email AS \"email!\" FROM users WHERE lower(email) = lower($1) AND active",
            email
        )
        .fetch_optional(db)
        .await?;
        let Some(user) = user else {
            return Ok(None);
        };
        let token = AccountLink::create(db, UserId(user.id), Purpose::Reset).await?;
        Ok(Some((user.email, token)))
    }

    /// What happens when someone follows the link in their verification email.
    /// With `approval`, the account then waits for an administrator.
    pub async fn verify(db: &PgPool, token: &str, approval: bool) -> Result<Verified> {
        let Some(id) = AccountLink::redeem(db, token, Purpose::Verify).await? else {
            return Ok(Verified::Invalid);
        };
        let signup = approval.then_some("pending");
        let done = sqlx::query!(
            "UPDATE users SET active = $2, signup = $3 WHERE id = $1 AND signup = 'unverified'",
            id.0,
            !approval,
            signup
        )
        .execute(db)
        .await?;
        Ok(match (done.rows_affected(), approval) {
            (0, _) => Verified::Invalid,
            (_, true) => Verified::AwaitingApproval,
            (_, false) => Verified::Active,
        })
    }

    pub async fn set_roles(db: &PgPool, id: UserId, roles: &[RoleId]) -> Result<()> {
        let mut tx = db.begin().await?;
        set_roles(&mut tx, id.0, roles).await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn log_out(db: &PgPool, token: &str) -> Result<()> {
        sqlx::query!(
            "DELETE FROM sessions WHERE token_hash = $1",
            hash_token(token)
        )
        .execute(db)
        .await?;
        Ok(())
    }
}

/// Trims an email address and checks that it looks like one. Empty means none.
fn clean_email(email: Option<&str>) -> Result<Option<String>> {
    let Some(email) = email.map(str::trim).filter(|email| !email.is_empty()) else {
        return Ok(None);
    };
    let valid = email.chars().count() <= MAX_EMAIL_LENGTH
        && !email.contains(char::is_whitespace)
        && email.split_once('@').is_some_and(|(local, domain)| {
            !local.is_empty() && !domain.is_empty() && !domain.contains('@')
        });
    if valid {
        Ok(Some(email.to_owned()))
    } else {
        Err(Error::InvalidEmail)
    }
}

fn unique_error(error: sqlx::Error, name: &str, email: Option<&str>) -> Error {
    match error.as_database_error() {
        Some(cause) if cause.is_unique_violation() => {
            if cause.constraint() == Some("users_email") {
                Error::EmailTaken(email.unwrap_or_default().to_owned())
            } else {
                Error::NameTaken(name.to_owned())
            }
        }
        _ => error.into(),
    }
}

async fn set_roles(db: &mut PgConnection, user: i64, roles: &[RoleId]) -> Result<()> {
    // Every user has the authenticated role, so it is not stored.
    let roles: Vec<_> = roles
        .iter()
        .filter(|id| !id.is_built_in())
        .map(RoleId::to_string)
        .collect();
    sqlx::query!("DELETE FROM user_roles WHERE user_id = $1", user)
        .execute(&mut *db)
        .await?;
    sqlx::query!(
        "INSERT INTO user_roles (user_id, role_id) SELECT $1, unnest($2::text[])",
        user,
        &roles
    )
    .execute(db)
    .await?;
    Ok(())
}

pub(crate) async fn load_roles(db: &PgPool, id: UserId, name: String) -> Result<User> {
    let roles = sqlx::query_scalar!("SELECT role_id FROM user_roles WHERE user_id = $1", id.0)
        .fetch_all(db)
        .await?;
    let roles = roles
        .into_iter()
        .map(RoleId::new)
        .collect::<Result<Vec<_>>>()?;
    Ok(User {
        name,
        account: Account::user(id, roles),
    })
}

pub(crate) fn new_token() -> String {
    let [a, b] = rand::random::<[u128; 2]>();
    format!("{a:032x}{b:032x}")
}

/// Sessions are stored by hash, so a leaked database cannot be used to log in.
pub(crate) fn hash_token(token: &str) -> Vec<u8> {
    Sha256::digest(token).to_vec()
}

// Hashing is slow on purpose, so it runs off the async threads.

async fn hash_password(password: String) -> Result<String> {
    tokio::task::spawn_blocking(move || {
        Ok(Argon2::default()
            .hash_password(password.as_bytes())?
            .to_string())
    })
    .await?
}

async fn verify_password(password: String, hash: String) -> Result<bool> {
    tokio::task::spawn_blocking(move || {
        match Argon2::default().verify_password(password.as_bytes(), hash.as_str()) {
            Ok(()) => Ok(true),
            Err(argon2::password_hash::Error::PasswordInvalid) => Ok(false),
            Err(error) => Err(error.into()),
        }
    })
    .await?
}
