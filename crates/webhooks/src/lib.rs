//! Webhooks: other websites are told, with a signed request, when content
//! changes.
//!
//! Secrets are encrypted with `SECRET_KEY` and shown once. Requests only go to
//! addresses on the public internet, see [`guard`].

pub mod guard;
mod permission;
mod send;
pub mod sign;
mod store;
mod watch;

use rustpal_core::{SecretError, SecretKey};
use sqlx::PgPool;

pub use permission::{ADMINISTER_WEBHOOKS, permissions};
pub use send::{DELIVER_JOB, Deliver};
pub use store::{Delivery, Error, Form, Result, Webhook};
pub use watch::{Prune, Subscriber, WebhookStatus};

/// What is known about `SECRET_KEY`.
#[derive(Clone, Debug)]
pub enum Key {
    Ready(SecretKey),
    Missing,
    Invalid,
}

impl Key {
    pub fn from_env() -> Self {
        match SecretKey::from_env() {
            Ok(Some(key)) => Self::Ready(key),
            Ok(None) | Err(SecretError::Missing) => Self::Missing,
            Err(_) => Self::Invalid,
        }
    }
}

/// The webhooks of the site. Cheap to clone.
#[derive(Clone)]
pub struct Webhooks {
    pub(crate) db: PgPool,
    pub(crate) key: Key,
    pub(crate) allow_private: bool,
}

impl Webhooks {
    /// With `allow_private`, webhooks may use `http` and private addresses.
    /// That is for development and tests only.
    pub fn new(db: PgPool, key: Key, allow_private: bool) -> Self {
        Self {
            db,
            key,
            allow_private,
        }
    }

    /// With `SECRET_KEY` and `WEBHOOKS_ALLOW_PRIVATE` from the environment.
    pub fn from_env(db: PgPool) -> Self {
        let allow_private = std::env::var("WEBHOOKS_ALLOW_PRIVATE").is_ok_and(|value| value == "1");
        Self::new(db, Key::from_env(), allow_private)
    }

    pub fn key(&self) -> &Key {
        &self.key
    }

    /// Whether `http` and private addresses are allowed.
    pub fn allows_private(&self) -> bool {
        self.allow_private
    }

    /// Whether webhooks are turned on, which needs a good key.
    pub fn is_on(&self) -> bool {
        matches!(self.key, Key::Ready(_))
    }
}
