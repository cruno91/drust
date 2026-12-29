use std::net::IpAddr;

use argon2::{
    Argon2,
    password_hash::{PasswordHasher, PasswordVerifier},
};
use sha2::{Digest, Sha256};
use sqlx::{PgConnection, PgPool};

use crate::{
    ADMINISTER_PERMISSIONS, Account, AccountLink, Error, Purpose, Result, RoleId, Roles, UserId,
    account_link::Verified, login_limit,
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
    /// Registered themselves and has not confirmed their email address.
    pub unverified: bool,
    pub roles: Vec<RoleId>,
    /// Logging in needs a code from an authenticator app.
    pub two_factor: bool,
}

/// The outcome of asking to change an email address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EmailChange {
    /// Send this link to the new address.
    Link { email: String, token: String },
    /// Someone else uses the address, so tell them that instead.
    Taken(String),
    /// It is the address they have already.
    Same,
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

/// How a try to log in ended.
#[derive(Debug, PartialEq, Eq)]
pub enum LogIn {
    /// The token of the new session.
    Session(String),
    /// The token of a challenge: a code is still needed before a session starts.
    Challenge(String),
    /// The password is right, but an administrator has to approve the account.
    WaitingForApproval,
    /// The name or password is wrong, or the account is blocked.
    Refused,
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
        if let Some(email) = &email {
            release_unconfirmed(&mut tx, email).await?;
        }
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
        Ok(match Self::log_in_as(db, name, password, address).await? {
            LogIn::Session(token) => Some(token),
            LogIn::Challenge(_) | LogIn::WaitingForApproval | LogIn::Refused => None,
        })
    }

    /// Like `log_in`, but says when the password was right and an
    /// administrator has not approved the account yet. That is only said to
    /// someone who knows the password, so it tells nobody else anything.
    pub async fn log_in_as(
        db: &PgPool,
        name: &str,
        password: &str,
        address: IpAddr,
    ) -> Result<LogIn> {
        let name = name.trim();
        login_limit::start(db, name, address).await?;
        let user = sqlx::query!(
            "SELECT id, password_hash, active, signup = 'pending' AS \"waiting\" FROM users
            WHERE lower(name) = lower($1) OR lower(email) = lower($1)
            ORDER BY lower(name) = lower($1) DESC LIMIT 1",
            name
        )
        .fetch_optional(db)
        .await?;

        // A name wins over an address that is the same, so that nobody can take
        // over the login of someone whose name looks like an address.
        let user = user.filter(|user| user.active || user.waiting == Some(true));
        let Some(user) = user else {
            // Take as long as a wrong password would, so that response times do
            // not reveal which names exist.
            hash_password(password.to_owned()).await?;
            return Ok(LogIn::Refused);
        };
        if !verify_password(password.to_owned(), user.password_hash).await? {
            return Ok(LogIn::Refused);
        }
        if !user.active {
            return Ok(LogIn::WaitingForApproval);
        }

        login_limit::clear(db, name, address).await?;
        if crate::two_factor::is_enrolled(db, UserId(user.id)).await? {
            // Someone who has the password but not the code cannot try again
            // by starting over.
            if Self::second_step_locked(db, UserId(user.id)).await? {
                return Err(Error::TooManyAttempts);
            }
            let token = crate::two_factor::start_challenge(db, UserId(user.id)).await?;
            return Ok(LogIn::Challenge(token));
        }
        Ok(LogIn::Session(
            Self::start_session(db, UserId(user.id), false).await?,
        ))
    }

    /// Starts a session for someone who is already known to be who they say
    /// they are, and returns its token. `via_sso` is for sessions that began
    /// at an identity provider, which has its own second step.
    pub async fn start_session(db: &PgPool, id: UserId, via_sso: bool) -> Result<String> {
        let token = new_token();
        sqlx::query!("DELETE FROM sessions WHERE expires_at < now()")
            .execute(db)
            .await?;
        sqlx::query!(
            "INSERT INTO sessions (token_hash, user_id, expires_at, via_sso)
            VALUES ($1, $2, now() + interval '14 days', $3)",
            hash_token(&token),
            id.0,
            via_sso
        )
        .execute(db)
        .await?;
        Ok(token)
    }

    /// Whether a session began at an identity provider.
    pub async fn is_sso_session(db: &PgPool, token: &str) -> Result<bool> {
        Ok(sqlx::query_scalar!(
            "SELECT via_sso FROM sessions WHERE token_hash = $1",
            hash_token(token)
        )
        .fetch_optional(db)
        .await?
        .unwrap_or(false))
    }

    /// The ID of the person with this name or email address.
    pub async fn find_id(db: &PgPool, name: &str) -> Result<Option<UserId>> {
        Ok(sqlx::query_scalar!(
            "SELECT id FROM users WHERE lower(name) = lower($1) OR lower(email) = lower($1)
            ORDER BY lower(name) = lower($1) DESC LIMIT 1",
            name.trim()
        )
        .fetch_optional(db)
        .await?
        .map(UserId))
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

    /// The account of an active user, with the roles they have now. `None` if
    /// the user is gone or blocked.
    pub async fn active_account(db: &PgPool, id: UserId) -> Result<Option<Account>> {
        let row = sqlx::query!("SELECT name FROM users WHERE id = $1 AND active", id.0)
            .fetch_optional(db)
            .await?;
        match row {
            Some(row) => Ok(Some(load_roles(db, id, row.name).await?.account)),
            None => Ok(None),
        }
    }

    /// All users by name.
    pub async fn list(db: &PgPool) -> Result<Vec<UserSummary>> {
        Ok(Self::find(db, "", 0, i64::MAX).await?.0)
    }

    /// One page of the users by name, and how many there are in all. `search`
    /// matches part of a name or an email address, whatever its case.
    pub async fn find(
        db: &PgPool,
        search: &str,
        offset: i64,
        limit: i64,
    ) -> Result<(Vec<UserSummary>, i64)> {
        // `%` and `_` in what people type are plain characters.
        let pattern = format!(
            "%{}%",
            search
                .trim()
                .replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_")
        );
        let total = sqlx::query_scalar!(
            r#"SELECT count(*) AS "count!" FROM users
            WHERE name ILIKE $1 OR email ILIKE $1"#,
            pattern
        )
        .fetch_one(db)
        .await?;
        let rows = sqlx::query!(
            r#"SELECT id, name, email, active, coalesce(signup = 'pending', false) AS "awaiting_approval!",
                coalesce(signup = 'unverified', false) AS "unverified!",
                ARRAY(SELECT role_id FROM user_roles WHERE user_id = users.id) AS "roles!",
                EXISTS(SELECT 1 FROM user_totp WHERE user_id = users.id AND confirmed_at IS NOT NULL) AS "two_factor!"
            FROM users WHERE name ILIKE $1 OR email ILIKE $1
            ORDER BY lower(name), id OFFSET $2 LIMIT $3"#,
            pattern,
            offset,
            limit
        )
        .fetch_all(db)
        .await?;
        let users = rows
            .into_iter()
            .map(|row| {
                summary_of(
                    row.id,
                    row.name,
                    row.email,
                    (row.active, row.awaiting_approval, row.unverified),
                    row.roles,
                    row.two_factor,
                )
            })
            .collect::<Result<_>>()?;
        Ok((users, total))
    }

    /// One user as administrators see them, or `None` if there is no such one.
    pub async fn summary(db: &PgPool, id: UserId) -> Result<Option<UserSummary>> {
        let row = sqlx::query!(
            r#"SELECT name, email, active, coalesce(signup = 'pending', false) AS "awaiting_approval!",
                coalesce(signup = 'unverified', false) AS "unverified!",
                ARRAY(SELECT role_id FROM user_roles WHERE user_id = users.id) AS "roles!",
                EXISTS(SELECT 1 FROM user_totp WHERE user_id = users.id AND confirmed_at IS NOT NULL) AS "two_factor!"
            FROM users WHERE id = $1"#,
            id.0
        )
        .fetch_optional(db)
        .await?;
        row.map(|row| {
            summary_of(
                id.0,
                row.name,
                row.email,
                (row.active, row.awaiting_approval, row.unverified),
                row.roles,
                row.two_factor,
            )
        })
        .transpose()
    }

    /// The people waiting for an administrator to approve them, the longest
    /// waiting first, and how many there are in all.
    pub async fn waiting(db: &PgPool, limit: i64) -> Result<(Vec<UserSummary>, i64)> {
        let total = sqlx::query_scalar!(
            r#"SELECT count(*) AS "count!" FROM users WHERE signup = 'pending'"#
        )
        .fetch_one(db)
        .await?;
        let rows = sqlx::query!(
            r#"SELECT id, name, email, active, true AS "awaiting_approval!",
                false AS "unverified!",
                ARRAY(SELECT role_id FROM user_roles WHERE user_id = users.id) AS "roles!"
            FROM users WHERE signup = 'pending' ORDER BY created_at, id LIMIT $1"#,
            limit
        )
        .fetch_all(db)
        .await?;
        let users = rows
            .into_iter()
            .map(|row| {
                summary_of(
                    row.id,
                    row.name,
                    row.email,
                    (row.active, row.awaiting_approval, row.unverified),
                    row.roles,
                    false,
                )
            })
            .collect::<Result<_>>()?;
        Ok((users, total))
    }

    /// Lets people close their own account, once they prove with their
    /// password that it is them. What they own stays, without an owner.
    pub async fn close(db: &PgPool, id: UserId, password: &str) -> Result<()> {
        let hash = sqlx::query_scalar!("SELECT password_hash FROM users WHERE id = $1", id.0)
            .fetch_one(db)
            .await?;
        if !verify_password(password.to_owned(), hash).await? {
            return Err(Error::WrongPassword);
        }
        let mut tx = db.begin().await?;
        Self::delete(&mut tx, id).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Deletes the account. Its sessions, tokens, pending links and roles go
    /// with it, and so do emails that are still waiting to be sent to its
    /// address. Content it owns stays, with no owner, so whoever wants it gone
    /// has to delete it first. Needs the connection of a transaction, so that
    /// it can be part of a larger change.
    pub async fn delete(db: &mut PgConnection, id: UserId) -> Result<()> {
        // Two administrators deleting each other at once must not leave none.
        sqlx::query!("LOCK TABLE users IN SHARE ROW EXCLUSIVE MODE")
            .execute(&mut *db)
            .await?;
        let roles = Roles::load(&mut *db).await?;
        let admin_roles: Vec<String> = roles
            .iter()
            .filter(|role| role.grants().contains(&ADMINISTER_PERMISSIONS))
            .map(|role| role.id().as_str().to_owned())
            .collect();
        // If everybody can administer, there is nothing to lock out.
        if !roles
            .get(&RoleId::authenticated())
            .is_some_and(|role| role.grants().contains(&ADMINISTER_PERMISSIONS))
        {
            let others = sqlx::query_scalar!(
                r#"SELECT count(DISTINCT users.id) AS "count!" FROM users
                JOIN user_roles ON user_roles.user_id = users.id
                WHERE users.active AND users.id <> $1 AND role_id = ANY($2)"#,
                id.0,
                &admin_roles
            )
            .fetch_one(&mut *db)
            .await?;
            let is_admin = sqlx::query_scalar!(
                r#"SELECT EXISTS (SELECT FROM user_roles WHERE user_id = $1 AND role_id = ANY($2))
                AS "is_admin!""#,
                id.0,
                &admin_roles
            )
            .fetch_one(&mut *db)
            .await?;
            if is_admin && others == 0 {
                return Err(Error::LastAdministrator);
            }
        }
        let email = sqlx::query_scalar!("SELECT email FROM users WHERE id = $1", id.0)
            .fetch_optional(&mut *db)
            .await?
            .flatten();
        // Also what was sent to an address that the person had not confirmed.
        let mut addresses: Vec<String> = sqlx::query_scalar!(
            "SELECT data FROM account_links WHERE user_id = $1 AND purpose = 'email'",
            id.0
        )
        .fetch_all(&mut *db)
        .await?
        .into_iter()
        .flatten()
        .collect();
        addresses.extend(email);
        sqlx::query!(
            "DELETE FROM jobs WHERE kind = 'send_email'
            AND lower(payload->>'to') = ANY(SELECT lower(address) FROM unnest($1::text[]) AS address)",
            &addresses
        )
        .execute(&mut *db)
        .await?;
        sqlx::query!("DELETE FROM users WHERE id = $1", id.0)
            .execute(&mut *db)
            .await?;
        Ok(())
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

    /// Blocks or unblocks someone. Either way they are no longer waiting to
    /// confirm their address or to be approved, so unblocking approves them
    /// and blocking rejects them, and an old link cannot undo it.
    pub async fn set_active(db: &PgPool, id: UserId, active: bool) -> Result<()> {
        let mut tx = db.begin().await?;
        sqlx::query!(
            "UPDATE users SET active = $2, signup = NULL WHERE id = $1",
            id.0,
            active
        )
        .execute(&mut *tx)
        .await?;
        if !active {
            sqlx::query!(
                "DELETE FROM account_links WHERE user_id = $1 AND purpose IN ('verify', 'email')",
                id.0
            )
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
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

    /// Changes the email address, without asking anyone to confirm it, for
    /// administrators. `None` or an empty one removes it. Links sent to the
    /// old address stop working.
    pub async fn set_email(db: &PgPool, id: UserId, email: Option<&str>) -> Result<()> {
        let email = clean_email(email)?;
        let mut tx = db.begin().await?;
        if let Some(email) = &email
            && name_exists(&mut tx, email).await?
        {
            return Err(Error::EmailTaken(email.clone()));
        }
        if let Some(email) = &email {
            release_unconfirmed(&mut tx, email).await?;
        }
        sqlx::query!("UPDATE users SET email = $2 WHERE id = $1", id.0, email)
            .execute(&mut *tx)
            .await
            .map_err(|error| unique_error(error, "", email.as_deref()))?;
        forget_links(&mut tx, id, &["reset", "verify", "email"]).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Starts changing someone's own email address, after checking their
    /// password. The address only changes when the link in `Started::Link` is
    /// followed (see `confirm_email`).
    pub async fn start_email_change(
        db: &PgPool,
        id: UserId,
        password: &str,
        email: &str,
    ) -> Result<EmailChange> {
        let hash = sqlx::query_scalar!("SELECT password_hash FROM users WHERE id = $1", id.0)
            .fetch_one(db)
            .await?;
        if !verify_password(password.to_owned(), hash).await? {
            return Err(Error::WrongPassword);
        }
        let Some(email) = clean_email(Some(email))? else {
            return Err(Error::InvalidEmail);
        };
        let mut conn = db.acquire().await?;
        let taken = sqlx::query_scalar!(
            r#"SELECT EXISTS (
                SELECT 1 FROM users
                WHERE lower(email) = lower($1) AND id <> $2 AND signup IS DISTINCT FROM 'unverified'
            ) AS "taken!""#,
            email,
            id.0
        )
        .fetch_one(&mut *conn)
        .await?;
        if taken || name_exists(&mut conn, &email).await? {
            return Ok(EmailChange::Taken(email));
        }
        let own = sqlx::query_scalar!(
            r#"SELECT lower(email) = lower($1) AS "own" FROM users WHERE id = $2"#,
            email,
            id.0
        )
        .fetch_one(&mut *conn)
        .await?;
        if own == Some(true) {
            return Ok(EmailChange::Same);
        }
        drop(conn);
        let token = AccountLink::create_with(db, id, Purpose::Email, Some(&email)).await?;
        Ok(EmailChange::Link { email, token })
    }

    /// Whether the link is one for a new email address that has not been used.
    pub async fn email_link_is_valid(db: &PgPool, token: &str) -> Result<bool> {
        AccountLink::check(db, token, Purpose::Email).await
    }

    /// Applies the change that a link from `start_email_change` holds. Returns
    /// the old address, if there was one, the new one and the account's name.
    /// `None` if the link
    /// does not work, or the address was taken in the meantime.
    pub async fn confirm_email(
        db: &PgPool,
        token: &str,
    ) -> Result<Option<(Option<String>, String, String)>> {
        let Some((id, Some(email))) = AccountLink::redeem_with(db, token, Purpose::Email).await?
        else {
            return Ok(None);
        };
        let mut tx = db.begin().await?;
        let account = sqlx::query!(
            "SELECT email, name, active FROM users WHERE id = $1 FOR UPDATE",
            id.0
        )
        .fetch_one(&mut *tx)
        .await?;
        if !account.active {
            return Ok(None);
        }
        let old = account.email;
        release_unconfirmed(&mut tx, &email).await?;
        if name_exists(&mut tx, &email).await? {
            return Ok(None);
        }
        let result = sqlx::query!("UPDATE users SET email = $2 WHERE id = $1", id.0, email)
            .execute(&mut *tx)
            .await;
        match result {
            Ok(_) => {}
            Err(error)
                if error
                    .as_database_error()
                    .is_some_and(|e| e.is_unique_violation()) =>
            {
                return Ok(None);
            }
            Err(error) => return Err(error.into()),
        }
        forget_links(&mut tx, id, &["reset", "verify", "email"]).await?;
        tx.commit().await?;
        Ok(Some((old, email, account.name)))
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
        forget_links(&mut tx, id, &["reset", "email", "verify"]).await?;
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
        // Whoever had access before may have made tokens that outlive the
        // password.
        sqlx::query!("DELETE FROM api_token WHERE user_id = $1", id.0)
            .execute(&mut *tx)
            .await?;
        forget_links(&mut tx, id, &["reset", "email", "verify"]).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Counts a request for a reset link against the limit for `address`,
    /// whether or not the address has an account. The count is never cleared,
    /// so that this cannot be used to flood someone with email.
    pub async fn limit_reset(db: &PgPool, email: &str, address: IpAddr) -> Result<()> {
        login_limit::start(db, &format!("reset:{}", email.trim()), address).await
    }

    /// Makes a reset link for the account with this email address, if there is
    /// an active one. Returns where to send it and the link's token.
    pub async fn reset_link(db: &PgPool, email: &str) -> Result<Option<(String, String)>> {
        let user = sqlx::query!(
            "SELECT id, email AS \"email!\" FROM users WHERE lower(email) = lower($1) AND active",
            email.trim()
        )
        .fetch_optional(db)
        .await?;
        let Some(user) = user else {
            return Ok(None);
        };
        let token = AccountLink::create(db, UserId(user.id), Purpose::Reset).await?;
        Ok(Some((user.email, token)))
    }

    /// `limit_reset` and then `reset_link`.
    pub async fn start_reset(
        db: &PgPool,
        email: &str,
        address: IpAddr,
    ) -> Result<Option<(String, String)>> {
        Self::limit_reset(db, email, address).await?;
        Self::reset_link(db, email).await
    }

    /// Uses up a verification link, which proves that whoever has it can read
    /// the mailbox, and returns a link for choosing the password. The person who
    /// registered did not choose one, because whoever fills in a form can be
    /// someone else than the owner of the address.
    pub async fn verify(db: &PgPool, token: &str) -> Result<Option<String>> {
        let Some(id) = AccountLink::redeem(db, token, Purpose::Verify).await? else {
            return Ok(None);
        };
        let waiting = sqlx::query_scalar!(
            r#"SELECT signup = 'unverified' AS "waiting" FROM users WHERE id = $1"#,
            id.0
        )
        .fetch_one(db)
        .await?;
        if waiting != Some(true) {
            return Ok(None);
        }
        Ok(Some(AccountLink::create(db, id, Purpose::Reset).await?))
    }

    /// Called after a password was chosen. For someone who is registering, the
    /// account then becomes usable, or waits for an administrator with
    /// `approval`. `None` for everyone else.
    pub async fn finish_signup(
        db: &PgPool,
        id: UserId,
        approval: bool,
    ) -> Result<Option<Verified>> {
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
            (0, _) => None,
            (_, true) => Some(Verified::AwaitingApproval),
            (_, false) => Some(Verified::Active),
        })
    }

    /// The name of the account a link belongs to, and whether it is still being
    /// registered, without using the link up.
    pub async fn link_owner(
        db: &PgPool,
        token: &str,
        purpose: Purpose,
    ) -> Result<Option<(String, bool)>> {
        let row = sqlx::query!(
            r#"SELECT name, coalesce(signup = 'unverified', false) AS "signing_up!"
            FROM account_links JOIN users ON users.id = user_id
            WHERE token_hash = $1 AND purpose = $2 AND expires_at > now()"#,
            hash_token(token),
            purpose.name()
        )
        .fetch_optional(db)
        .await?;
        Ok(row.map(|row| (row.name, row.signing_up)))
    }

    /// A password that nobody knows, for accounts whose owner has not chosen
    /// one yet.
    pub fn unusable_password() -> String {
        new_token()
    }

    /// Refused for an account that has not been confirmed yet, because the
    /// owner of the address has not chosen to have it.
    pub async fn set_roles(db: &PgPool, id: UserId, roles: &[RoleId]) -> Result<()> {
        let mut tx = db.begin().await?;
        let signing_up = sqlx::query_scalar!(
            r#"SELECT coalesce(signup = 'unverified', false) AS "signing_up!" FROM users WHERE id = $1"#,
            id.0
        )
        .fetch_optional(&mut *tx)
        .await?;
        if signing_up == Some(true) {
            return Err(Error::Unconfirmed);
        }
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

/// Links that were sent to an address that is no longer trusted.
async fn forget_links(db: &mut PgConnection, user: UserId, purposes: &[&str]) -> Result<()> {
    let purposes: Vec<String> = purposes
        .iter()
        .map(|purpose| (*purpose).to_owned())
        .collect();
    sqlx::query!(
        "DELETE FROM account_links WHERE user_id = $1 AND purpose = ANY($2)",
        user.0,
        &purposes
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Frees an address that only an account which was never confirmed holds. Its
/// owner chose nothing yet, and whoever registered it may not own the address.
async fn release_unconfirmed(db: &mut PgConnection, email: &str) -> Result<()> {
    sqlx::query!(
        "DELETE FROM users WHERE lower(email) = lower($1) AND signup = 'unverified'",
        email
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Whether someone has this name. A login by an address that is also a name
/// would go to the name, so the address cannot be used.
async fn name_exists(db: &mut PgConnection, name: &str) -> Result<bool> {
    let found = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM users WHERE lower(name) = lower($1)) AS "found!""#,
        name
    )
    .fetch_one(db)
    .await?;
    Ok(found)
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

pub fn new_token() -> String {
    let [a, b] = rand::random::<[u128; 2]>();
    format!("{a:032x}{b:032x}")
}

/// Sessions are stored by hash, so a leaked database cannot be used to log in.
pub fn hash_token(token: &str) -> Vec<u8> {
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

pub(crate) async fn verify_password(password: String, hash: String) -> Result<bool> {
    tokio::task::spawn_blocking(move || {
        match Argon2::default().verify_password(password.as_bytes(), hash.as_str()) {
            Ok(()) => Ok(true),
            Err(argon2::password_hash::Error::PasswordInvalid) => Ok(false),
            Err(error) => Err(error.into()),
        }
    })
    .await?
}

fn summary_of(
    id: i64,
    name: String,
    email: Option<String>,
    (active, awaiting_approval, unverified): (bool, bool, bool),
    roles: Vec<String>,
    two_factor: bool,
) -> Result<UserSummary> {
    Ok(UserSummary {
        id: UserId(id),
        name,
        email,
        active,
        awaiting_approval,
        unverified,
        roles: roles.into_iter().map(RoleId::new).collect::<Result<_>>()?,
        two_factor,
    })
}
