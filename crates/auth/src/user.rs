use std::net::IpAddr;

use argon2::{
    Argon2,
    password_hash::{PasswordHasher, PasswordVerifier},
};
use sha2::{Digest, Sha256};
use sqlx::{PgConnection, PgPool};

use crate::{Account, Error, Result, RoleId, UserId, login_limit};

const MIN_PASSWORD_LENGTH: usize = 8;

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
    pub active: bool,
    pub roles: Vec<RoleId>,
}

impl User {
    pub async fn create(
        db: &PgPool,
        name: &str,
        password: &str,
        roles: &[RoleId],
    ) -> Result<UserId> {
        if password.chars().count() < MIN_PASSWORD_LENGTH {
            return Err(Error::ShortPassword(MIN_PASSWORD_LENGTH));
        }
        let name = name.trim();
        if name.is_empty() {
            return Err(Error::EmptyName);
        }
        let hash = hash_password(password.to_owned()).await?;

        let mut tx = db.begin().await?;
        let id = sqlx::query_scalar!(
            "INSERT INTO users (name, password_hash) VALUES ($1, $2) RETURNING id",
            name,
            hash
        )
        .fetch_one(&mut *tx)
        .await
        .map_err(|error| match error.as_database_error() {
            Some(cause) if cause.is_unique_violation() => Error::NameTaken(name.to_owned()),
            _ => error.into(),
        })?;
        set_roles(&mut tx, id, roles).await?;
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
            "SELECT id, password_hash FROM users WHERE lower(name) = lower($1) AND active",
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
            r#"SELECT id, name, active,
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
                    active: row.active,
                    roles: row
                        .roles
                        .into_iter()
                        .map(RoleId::new)
                        .collect::<Result<_>>()?,
                })
            })
            .collect()
    }

    pub async fn set_active(db: &PgPool, id: UserId, active: bool) -> Result<()> {
        sqlx::query!("UPDATE users SET active = $2 WHERE id = $1", id.0, active)
            .execute(db)
            .await?;
        Ok(())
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
