//! Signing in with an identity provider through OpenID Connect.
//!
//! Providers are set up by administrators. A sign-in is the authorization
//! code flow with PKCE, a `state` that is also kept in the browser, and a
//! `nonce` in the ID token. People are matched to accounts by the identity
//! that the provider vouches for, by a verified email address, or by a link
//! that someone who is logged in makes themselves.

use std::time::Duration;

use openidconnect::{
    AuthorizationCode, ClientId, ClientSecret, CsrfToken, EndpointMaybeSet, EndpointNotSet,
    EndpointSet, IssuerUrl, Nonce, PkceCodeChallenge, PkceCodeVerifier, RedirectUrl, Scope,
    TokenResponse,
    core::{CoreAuthenticationFlow, CoreClient, CoreProviderMetadata},
    reqwest,
};
use rustpal_core::SecretKey;
use serde::{Deserialize, Serialize};
use std::net::IpAddr;

use sqlx::PgPool;

use crate::{
    Error, NewUser, Result, User, UserId,
    user::{hash_token, new_token},
};

const CLIENT_SECRET: &str = "oidc-client";
const LOGIN_SECRET: &str = "oidc-login";
/// Minutes that someone has at the provider to sign in.
const LOGIN_MINUTES: i32 = 10;
const TIMEOUT: Duration = Duration::from_secs(10);
const MAX_ID_LENGTH: usize = 40;
/// Sign-ins that one network can have open at once. Starting one reveals
/// nothing and costs only a redirect, so it is not counted against the login
/// limits, but nobody can fill the table, or use up what others may start.
const MAX_OPEN_PER_NETWORK: i64 = 20;

/// A provider as administrators see it. The client secret is never given out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Provider {
    pub id: String,
    pub label: String,
    pub issuer: String,
    pub client_id: String,
    pub has_secret: bool,
    pub enabled: bool,
    pub link_by_email: bool,
}

/// What administrators enter for a provider.
pub struct ProviderSettings<'a> {
    /// Lowercase letters, digits, `-` and `_`. It is part of the addresses.
    pub id: &'a str,
    pub label: &'a str,
    pub issuer: &'a str,
    pub client_id: &'a str,
    /// `None` keeps the one that is saved, and without one, there is none.
    pub client_secret: Option<&'a str>,
    pub enabled: bool,
    pub link_by_email: bool,
}

/// What a new sign-in leads to for a person without an account.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NewAccounts {
    /// Nobody can make an account for themselves.
    Closed,
    Open,
    /// An administrator approves each account before it can be used.
    NeedsApproval,
}

/// Where to send the person, and what to keep in their browser.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Start {
    pub url: String,
    /// Kept in a cookie. The provider sends it back, and they have to match.
    pub state: String,
}

/// How a sign-in ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignedIn {
    /// Someone with an account. Start their session.
    User(UserId),
    /// The account was just made, and waits for an administrator.
    AwaitingApproval,
    /// The provider was linked to the account of the person who is logged in.
    Linked(UserId),
}

#[derive(Serialize, Deserialize)]
struct Pending {
    nonce: String,
    verifier: String,
}

struct Stored {
    issuer: String,
    client_id: String,
    secret: Option<Vec<u8>>,
}

fn row_to_provider(
    id: String,
    label: String,
    issuer: String,
    client_id: String,
    has_secret: bool,
    enabled: bool,
    link_by_email: bool,
) -> Provider {
    Provider {
        id,
        label,
        issuer,
        client_id,
        has_secret,
        enabled,
        link_by_email,
    }
}

impl Provider {
    pub async fn list(db: &PgPool) -> Result<Vec<Self>> {
        let rows = sqlx::query!(
            r#"SELECT id, label, issuer, client_id, client_secret IS NOT NULL AS "has_secret!", enabled, link_by_email
            FROM oidc_provider ORDER BY lower(label)"#
        )
        .fetch_all(db)
        .await?;
        Ok(rows
            .into_iter()
            .map(|row| {
                row_to_provider(
                    row.id,
                    row.label,
                    row.issuer,
                    row.client_id,
                    row.has_secret,
                    row.enabled,
                    row.link_by_email,
                )
            })
            .collect())
    }

    /// The providers that people can sign in with: ID and label.
    pub async fn enabled(db: &PgPool) -> Result<Vec<(String, String)>> {
        let rows =
            sqlx::query!("SELECT id, label FROM oidc_provider WHERE enabled ORDER BY lower(label)")
                .fetch_all(db)
                .await?;
        Ok(rows.into_iter().map(|row| (row.id, row.label)).collect())
    }

    /// Adds a provider, or changes the one with this ID.
    pub async fn save(db: &PgPool, key: &SecretKey, settings: &ProviderSettings<'_>) -> Result<()> {
        let id = settings.id.trim();
        let valid_id = !id.is_empty()
            && id.len() <= MAX_ID_LENGTH
            && id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_');
        if !valid_id {
            return Err(Error::InvalidProvider(
                "Use lowercase letters, digits, - and _ for the ID.",
            ));
        }
        let label = settings.label.trim();
        if label.is_empty() {
            return Err(Error::InvalidProvider("Enter a name for the button."));
        }
        let issuer = check_issuer(settings.issuer)?;
        let client_id = settings.client_id.trim();
        if client_id.is_empty() {
            return Err(Error::InvalidProvider("Enter the client ID."));
        }
        let secret = match settings.client_secret.map(str::trim) {
            Some(secret) if !secret.is_empty() => Some(key.seal(CLIENT_SECRET, secret.as_bytes())?),
            _ => None,
        };
        let mut tx = db.begin().await?;
        // Subjects are only unique for one issuer, so a provider that now
        // points elsewhere cannot keep who was linked through the old one.
        let before = sqlx::query_scalar!("SELECT issuer FROM oidc_provider WHERE id = $1", id)
            .fetch_optional(&mut *tx)
            .await?;
        if before.is_some_and(|before| before != issuer) {
            sqlx::query!("DELETE FROM user_identity WHERE provider = $1", id)
                .execute(&mut *tx)
                .await?;
            sqlx::query!("DELETE FROM oidc_login WHERE provider = $1", id)
                .execute(&mut *tx)
                .await?;
        }
        sqlx::query!(
            "INSERT INTO oidc_provider (id, label, issuer, client_id, client_secret, enabled, link_by_email)
            VALUES ($1, $2, $3, $4, $5, $6, $7)
            ON CONFLICT (id) DO UPDATE SET label = $2, issuer = $3, client_id = $4,
                client_secret = coalesce($5, oidc_provider.client_secret), enabled = $6,
                link_by_email = $7",
            id,
            label,
            issuer,
            client_id,
            secret,
            settings.enabled,
            settings.link_by_email
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Removes a provider, and with it everyone's links to it.
    pub async fn delete(db: &PgPool, id: &str) -> Result<()> {
        sqlx::query!("DELETE FROM oidc_provider WHERE id = $1", id)
            .execute(db)
            .await?;
        Ok(())
    }
}

fn is_secure(url: &url::Url) -> bool {
    let local = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
    url.scheme() == "https" || (url.scheme() == "http" && local)
}

/// The issuer has to be reached over HTTPS, apart from this computer, so that
/// nobody on the way can change the keys that are found there.
fn check_issuer(issuer: &str) -> Result<String> {
    let issuer = issuer.trim();
    let url = url::Url::parse(issuer)
        .map_err(|_| Error::InvalidProvider("Enter the address of the provider."))?;
    let local = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
    let allowed = url.scheme() == "https" || (url.scheme() == "http" && local);
    if !allowed || url.host_str().is_none() || !url.username().is_empty() {
        return Err(Error::InvalidProvider(
            "The address of the provider must start with https://.",
        ));
    }
    Ok(issuer.to_owned())
}

async fn stored(db: &PgPool, id: &str) -> Result<Stored> {
    sqlx::query!(
        "SELECT issuer, client_id, client_secret FROM oidc_provider WHERE id = $1 AND enabled",
        id
    )
    .fetch_optional(db)
    .await?
    .map(|row| Stored {
        issuer: row.issuer,
        client_id: row.client_id,
        secret: row.client_secret,
    })
    .ok_or(Error::SignIn("unknown or disabled provider"))
}

type Client = CoreClient<
    EndpointSet,
    EndpointNotSet,
    EndpointNotSet,
    EndpointNotSet,
    EndpointMaybeSet,
    EndpointMaybeSet,
>;

/// Finds out what the provider offers, and sets up the client for it.
async fn connect(
    key: &SecretKey,
    stored: &Stored,
    redirect_url: &str,
) -> Result<(Client, reqwest::Client)> {
    let failed = Error::SignIn("could not reach the provider");
    let http = reqwest::ClientBuilder::new()
        // Following redirects would let a provider send the server anywhere.
        .redirect(reqwest::redirect::Policy::none())
        .timeout(TIMEOUT)
        .build()
        .map_err(|_| Error::SignIn("could not build the HTTP client"))?;
    let issuer = IssuerUrl::new(stored.issuer.clone())
        .map_err(|_| Error::SignIn("the issuer is not an address"))?;
    let metadata = CoreProviderMetadata::discover_async(issuer, &http)
        .await
        .map_err(|_| failed)?;
    // What discovery found is where the code and the client secret go.
    let token_url = metadata
        .token_endpoint()
        .ok_or(Error::SignIn("the provider has no token address"))?;
    if ![
        token_url.url(),
        metadata.jwks_uri().url(),
        metadata.authorization_endpoint().url(),
    ]
    .into_iter()
    .all(is_secure)
    {
        return Err(Error::SignIn("the provider uses an address without https"));
    }
    let secret = match &stored.secret {
        Some(sealed) => {
            let plain = key.open(CLIENT_SECRET, sealed)?;
            Some(ClientSecret::new(String::from_utf8(plain).map_err(
                |_| Error::SignIn("the client secret is unreadable"),
            )?))
        }
        None => None,
    };
    let redirect = RedirectUrl::new(redirect_url.to_owned())
        .map_err(|_| Error::SignIn("the redirect address is not an address"))?;
    let client = CoreClient::from_provider_metadata(
        metadata,
        ClientId::new(stored.client_id.clone()),
        secret,
    )
    .set_redirect_uri(redirect);
    Ok((client, http))
}

/// Starts a sign-in at `provider`. `redirect_url` is where the provider sends
/// the person back, built from the site's own address. `link_user` is set
/// when someone who is logged in adds the provider to their account.
pub async fn begin(
    db: &PgPool,
    key: &SecretKey,
    provider: &str,
    redirect_url: &str,
    link_user: Option<UserId>,
    address: IpAddr,
) -> Result<Start> {
    let stored = stored(db, provider).await?;
    let (client, _) = connect(key, &stored, redirect_url).await?;
    let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
    let (url, csrf, nonce) = client
        .authorize_url(
            CoreAuthenticationFlow::AuthorizationCode,
            // The state is also kept in a cookie, so that only the browser
            // that started the sign-in can finish it.
            || CsrfToken::new(new_token()),
            Nonce::new_random,
        )
        .set_pkce_challenge(challenge)
        .add_scope(Scope::new("email".to_owned()))
        .add_scope(Scope::new("profile".to_owned()))
        .url();
    let pending = Pending {
        nonce: nonce.secret().clone(),
        verifier: verifier.secret().clone(),
    };
    let sealed = key.seal(
        LOGIN_SECRET,
        &serde_json::to_vec(&pending).map_err(|_| Error::SignIn("could not keep the nonce"))?,
    )?;
    sqlx::query!("DELETE FROM oidc_login WHERE expires_at < now()")
        .execute(db)
        .await?;
    let network = crate::network(address);
    let mut tx = db.begin().await?;
    // One start at a time for a network, so that the count and the insert
    // cannot be raced past the limit.
    sqlx::query!(
        "SELECT pg_advisory_xact_lock(hashtext($1))",
        format!("oidc:{network}")
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!("DELETE FROM oidc_login WHERE expires_at < now()")
        .execute(&mut *tx)
        .await?;
    let open = sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!" FROM oidc_login WHERE network = $1 AND expires_at > now()"#,
        network
    )
    .fetch_one(&mut *tx)
    .await?;
    if open >= MAX_OPEN_PER_NETWORK {
        return Err(Error::TooManyAttempts);
    }
    sqlx::query!(
        "INSERT INTO oidc_login (state_hash, provider, secret, link_user_id, network, expires_at)
        VALUES ($1, $2, $3, $4, $5, now() + make_interval(mins => $6))",
        hash_token(csrf.secret()),
        provider,
        sealed,
        link_user.map(|user| user.0),
        network,
        LOGIN_MINUTES
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Start {
        url: url.to_string(),
        state: csrf.secret().clone(),
    })
}

/// What the provider sent back, and what the browser kept.
pub struct Answer<'a> {
    pub code: &'a str,
    pub state: &'a str,
    /// The state from the cookie.
    pub cookie_state: &'a str,
}

/// Finishes a sign-in. Everything that can go wrong is `Error::SignIn`, with
/// a reason for the log that the person is not shown.
pub async fn finish(
    db: &PgPool,
    key: &SecretKey,
    provider: &str,
    redirect_url: &str,
    answer: &Answer<'_>,
    current_user: Option<UserId>,
    accounts: NewAccounts,
) -> Result<SignedIn> {
    if answer.state.is_empty() || answer.state != answer.cookie_state {
        return Err(Error::SignIn("the state does not match the browser"));
    }
    // Used up here, so that an answer can be used once.
    let row = sqlx::query!(
        "DELETE FROM oidc_login
        WHERE state_hash = $1 AND provider = $2 AND expires_at > now()
        RETURNING secret, link_user_id",
        hash_token(answer.state),
        provider
    )
    .fetch_optional(db)
    .await?
    .ok_or(Error::SignIn("the sign-in is unknown or too old"))?;
    let link_user = row.link_user_id.map(UserId);
    if link_user.is_some() && link_user != current_user {
        return Err(Error::SignIn(
            "the person who started linking is not logged in",
        ));
    }
    let pending: Pending = serde_json::from_slice(&key.open(LOGIN_SECRET, &row.secret)?)
        .map_err(|_| Error::SignIn("the sign-in could not be read"))?;

    let stored = stored(db, provider).await?;
    let (client, http) = connect(key, &stored, redirect_url).await?;
    let token = client
        .exchange_code(AuthorizationCode::new(answer.code.to_owned()))
        .map_err(|_| Error::SignIn("the provider has no token address"))?
        .set_pkce_verifier(PkceCodeVerifier::new(pending.verifier))
        .request_async(&http)
        .await
        .map_err(|_| Error::SignIn("the code was refused"))?;
    let id_token = token
        .id_token()
        .ok_or(Error::SignIn("the provider sent no ID token"))?;
    let claims = id_token
        .claims(&client.id_token_verifier(), &Nonce::new(pending.nonce))
        .map_err(|_| Error::SignIn("the ID token is not valid"))?;

    let subject = claims.subject().as_str().to_owned();
    let email = claims
        .email()
        .map(|email| email.as_str().to_owned())
        .filter(|_| claims.email_verified() == Some(true));
    let username = claims
        .preferred_username()
        .map(|name| name.as_str().to_owned());

    let known = sqlx::query_scalar!(
        "SELECT user_id FROM user_identity WHERE provider = $1 AND subject = $2",
        provider,
        subject
    )
    .fetch_optional(db)
    .await?
    .map(UserId);

    if let Some(user) = link_user {
        return link(db, provider, &subject, user, known).await;
    }
    if let Some(user) = known {
        ensure_active(db, user).await?;
        return Ok(SignedIn::User(user));
    }
    let Some(email) = email else {
        return Err(Error::SignIn("no verified email address"));
    };
    let existing = sqlx::query!(
        r#"SELECT id, active, signup IS NULL AS "confirmed!",
            EXISTS(SELECT 1 FROM user_totp WHERE user_id = users.id AND confirmed_at IS NOT NULL) AS "two_factor!",
            EXISTS(SELECT 1 FROM user_roles WHERE user_id = users.id
                AND role_id NOT IN ('authenticated', 'anonymous')) AS "has_roles!"
        FROM users WHERE lower(email) = lower($1)"#,
        email
    )
    .fetch_optional(db)
    .await?;
    if let Some(existing) = existing {
        // Unless the administrators trust this provider to verify addresses,
        // an address that is taken is not a way in. The new account would
        // collide with it, so the person gets the same failure page.
        let trusted = sqlx::query_scalar!(
            "SELECT link_by_email FROM oidc_provider WHERE id = $1",
            provider
        )
        .fetch_optional(db)
        .await?
        .unwrap_or(false);
        if !trusted {
            return Err(Error::SignIn("the provider may not link accounts by email"));
        }
        // The provider vouches for the address, but a blocked account, or one
        // that was never confirmed, stays as it is.
        if !existing.active || !existing.confirmed {
            return Err(Error::SignIn("the matching account cannot be used"));
        }
        // Whoever can change an account's email address could otherwise take
        // over an account with more than the default, past its second step.
        // Those are only linked by the person who owns them, when logged in.
        if existing.two_factor || existing.has_roles {
            return Err(Error::SignIn(
                "the matching account can only be linked by its owner",
            ));
        }
        let user = UserId(existing.id);
        add_identity(db, provider, &subject, user).await?;
        return Ok(SignedIn::User(user));
    }
    create(
        db,
        provider,
        &subject,
        &email,
        username.as_deref(),
        accounts,
    )
    .await
}

async fn ensure_active(db: &PgPool, user: UserId) -> Result<()> {
    let active = sqlx::query_scalar!("SELECT active FROM users WHERE id = $1", user.0)
        .fetch_optional(db)
        .await?;
    if active == Some(true) {
        Ok(())
    } else {
        Err(Error::SignIn("the account is blocked"))
    }
}

/// Links an identity to the account of the person who asked to. It cannot
/// take over one that belongs to someone else.
async fn link(
    db: &PgPool,
    provider: &str,
    subject: &str,
    user: UserId,
    known: Option<UserId>,
) -> Result<SignedIn> {
    match known {
        Some(owner) if owner == user => Ok(SignedIn::Linked(user)),
        Some(_) => Err(Error::SignIn("the identity belongs to another account")),
        None => {
            add_identity(db, provider, subject, user).await?;
            Ok(SignedIn::Linked(user))
        }
    }
}

/// An account has one identity at each provider. A second one would be
/// someone else's, such as another person's work account.
async fn add_identity(db: &PgPool, provider: &str, subject: &str, user: UserId) -> Result<()> {
    let taken = sqlx::query_scalar!(
        r#"SELECT EXISTS(SELECT 1 FROM user_identity WHERE provider = $1 AND user_id = $2) AS "taken!""#,
        provider,
        user.0
    )
    .fetch_one(db)
    .await?;
    if taken {
        return Err(Error::SignIn(
            "the account has another identity at this provider",
        ));
    }
    sqlx::query!(
        "INSERT INTO user_identity (provider, subject, user_id) VALUES ($1, $2, $3)",
        provider,
        subject,
        user.0
    )
    .execute(db)
    .await
    .map_err(|_| Error::SignIn("the identity could not be saved"))?;
    Ok(())
}

async fn create(
    db: &PgPool,
    provider: &str,
    subject: &str,
    email: &str,
    username: Option<&str>,
    accounts: NewAccounts,
) -> Result<SignedIn> {
    if accounts == NewAccounts::Closed {
        return Err(Error::SignIn("accounts cannot be made by signing in"));
    }
    let base = username
        .map(str::to_owned)
        .or_else(|| email.split('@').next().map(str::to_owned))
        .unwrap_or_default();
    let base: String = base
        .chars()
        .filter(|c| *c != '@' && !c.is_control())
        .collect::<String>()
        .trim()
        .chars()
        .take(40)
        .collect();
    let base = if base.is_empty() {
        "user".to_owned()
    } else {
        base
    };
    let active = accounts == NewAccounts::Open;
    for attempt in 1..=20 {
        let name = if attempt == 1 {
            base.clone()
        } else {
            format!("{base}-{attempt}")
        };
        let created = User::create_with(
            db,
            NewUser {
                name: &name,
                email: Some(email),
                password: &User::unusable_password(),
                roles: &[],
                active,
                unverified: false,
            },
        )
        .await;
        let user = match created {
            Ok(user) => user,
            Err(Error::NameTaken(_)) => continue,
            Err(_) => return Err(Error::SignIn("the account could not be made")),
        };
        if !active {
            sqlx::query!("UPDATE users SET signup = 'pending' WHERE id = $1", user.0)
                .execute(db)
                .await?;
        }
        add_identity(db, provider, subject, user).await?;
        return Ok(if active {
            SignedIn::User(user)
        } else {
            SignedIn::AwaitingApproval
        });
    }
    Err(Error::SignIn("no free name was found"))
}

/// The providers that an account is linked to: ID and label.
pub async fn identities(db: &PgPool, user: UserId) -> Result<Vec<(String, String)>> {
    let rows = sqlx::query!(
        "SELECT provider, label FROM user_identity
        JOIN oidc_provider ON oidc_provider.id = provider WHERE user_id = $1 ORDER BY lower(label)",
        user.0
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| (row.provider, row.label))
        .collect())
}

/// Removes the link between an account and a provider.
pub async fn unlink(db: &PgPool, user: UserId, provider: &str) -> Result<()> {
    sqlx::query!(
        "DELETE FROM user_identity WHERE user_id = $1 AND provider = $2",
        user.0,
        provider
    )
    .execute(db)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn providers_must_use_https_apart_from_this_computer() {
        assert!(check_issuer("https://accounts.example.com").is_ok());
        assert!(check_issuer("http://localhost:8080").is_ok());
        assert!(check_issuer("http://127.0.0.1:9").is_ok());
        assert!(check_issuer("http://accounts.example.com").is_err());
        assert!(check_issuer("ftp://accounts.example.com").is_err());
        assert!(check_issuer("https://user:pass@accounts.example.com").is_err());
        assert!(check_issuer("not an address").is_err());
    }
}
