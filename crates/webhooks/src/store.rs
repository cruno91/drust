//! Saving webhooks and what was sent.

use std::collections::BTreeMap;

use rustpal_core::{ContentEventKind, SecretKey};
use serde::Serialize;
use sqlx::types::Json;

use crate::{Key, Webhooks, guard, sign};

pub type Result<T, E = Error> = std::result::Result<T, E>;

const PURPOSE: &str = "webhook";

#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// What is wrong, by form field.
    #[error("the webhook is not valid")]
    Invalid(BTreeMap<String, String>),
    #[error("Webhooks are off. Set SECRET_KEY to turn them on.")]
    Off,
    #[error("This webhook no longer exists.")]
    NotFound,
    #[error("the secret could not be read: {0}")]
    Secret(#[from] rustpal_core::SecretError),
    #[error("database query failed")]
    Database(#[from] sqlx::Error),
    #[error(transparent)]
    System(#[from] rustpal_system::Error),
}

/// A webhook, without its secret.
#[derive(Debug, Clone, Serialize)]
pub struct Webhook {
    pub id: i64,
    pub label: String,
    pub url: String,
    pub events: Vec<String>,
    pub content_types: Vec<String>,
    pub active: bool,
}

/// What administrators enter.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct Form {
    pub label: String,
    pub url: String,
    #[serde(default)]
    pub events: Vec<String>,
    #[serde(default)]
    pub content_types: Vec<String>,
    #[serde(default = "yes")]
    pub active: bool,
}

fn yes() -> bool {
    true
}

/// One try to send.
#[derive(Debug, Clone, Serialize)]
pub struct Delivery {
    pub id: i64,
    pub event: serde_json::Value,
    pub status: Option<i32>,
    pub error: Option<String>,
    pub duration_ms: Option<i32>,
    pub at: String,
}

impl Webhooks {
    fn secret_key(&self) -> Result<&SecretKey> {
        match &self.key {
            Key::Ready(key) => Ok(key),
            _ => Err(Error::Off),
        }
    }

    async fn clean(&self, form: &Form) -> Result<Form> {
        let mut errors = BTreeMap::new();
        let label = form.label.trim().to_owned();
        if label.is_empty() {
            errors.insert("label".into(), "Enter a name.".into());
        } else if label.chars().count() > 100 {
            errors.insert("label".into(), "Use at most 100 letters.".into());
        }
        let url = form.url.trim().to_owned();
        if url.len() > 2000 {
            errors.insert("url".into(), "This address is too long.".into());
        } else if let Err(error) = guard::resolve(&url, self.allow_private).await {
            errors.insert("url".into(), error.to_string());
        }
        let mut events = vec![];
        for name in &form.events {
            if ContentEventKind::from_name(name).is_none() {
                errors.insert(
                    "events".into(),
                    "Choose from the events in the list.".into(),
                );
            } else if !events.contains(name) {
                events.push(name.clone());
            }
        }
        if events.is_empty() {
            errors.insert("events".into(), "Choose at least one event.".into());
        }
        let mut content_types: Vec<String> = form
            .content_types
            .iter()
            .map(|id| id.trim().to_owned())
            .filter(|id| !id.is_empty())
            .collect();
        content_types.sort();
        content_types.dedup();
        if !errors.is_empty() {
            return Err(Error::Invalid(errors));
        }
        Ok(Form {
            label,
            url,
            events,
            content_types,
            active: form.active,
        })
    }

    pub async fn list(&self) -> Result<Vec<Webhook>> {
        Ok(sqlx::query_as!(
            Webhook,
            "SELECT id, label, url, events, content_types, active FROM webhook ORDER BY id"
        )
        .fetch_all(&self.db)
        .await?)
    }

    pub async fn get(&self, id: i64) -> Result<Webhook> {
        sqlx::query_as!(
            Webhook,
            "SELECT id, label, url, events, content_types, active FROM webhook WHERE id = $1",
            id
        )
        .fetch_optional(&self.db)
        .await?
        .ok_or(Error::NotFound)
    }

    /// Makes a webhook. The secret is returned here and nowhere else.
    pub async fn create(&self, form: &Form) -> Result<(Webhook, String)> {
        let key = self.secret_key()?;
        let form = self.clean(form).await?;
        let secret = sign::new_secret();
        let sealed = key.seal(PURPOSE, secret.as_bytes())?;
        let id = sqlx::query_scalar!(
            "INSERT INTO webhook (label, url, events, content_types, secret, active)
            VALUES ($1, $2, $3, $4, $5, $6) RETURNING id",
            form.label,
            form.url,
            &form.events,
            &form.content_types,
            sealed,
            form.active
        )
        .fetch_one(&self.db)
        .await?;
        Ok((self.get(id).await?, secret))
    }

    pub async fn update(&self, id: i64, form: &Form) -> Result<()> {
        self.secret_key()?;
        let form = self.clean(form).await?;
        let done = sqlx::query!(
            "UPDATE webhook SET label = $2, url = $3, events = $4, content_types = $5, active = $6
            WHERE id = $1",
            id,
            form.label,
            form.url,
            &form.events,
            &form.content_types,
            form.active
        )
        .execute(&self.db)
        .await?;
        if done.rows_affected() == 0 {
            return Err(Error::NotFound);
        }
        Ok(())
    }

    /// Replaces the secret. The new one is returned here and nowhere else.
    pub async fn new_secret(&self, id: i64) -> Result<String> {
        let key = self.secret_key()?;
        let secret = sign::new_secret();
        let done = sqlx::query!(
            "UPDATE webhook SET secret = $2 WHERE id = $1",
            id,
            key.seal(PURPOSE, secret.as_bytes())?
        )
        .execute(&self.db)
        .await?;
        if done.rows_affected() == 0 {
            return Err(Error::NotFound);
        }
        Ok(secret)
    }

    pub async fn delete(&self, id: i64) -> Result<()> {
        sqlx::query!("DELETE FROM webhook WHERE id = $1", id)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    /// The secret in the form that signs, for sending only.
    pub(crate) async fn secret(&self, id: i64) -> Result<String> {
        let key = self.secret_key()?;
        let sealed = sqlx::query_scalar!("SELECT secret FROM webhook WHERE id = $1", id)
            .fetch_optional(&self.db)
            .await?
            .ok_or(Error::NotFound)?;
        let plain = key.open(PURPOSE, &sealed)?;
        String::from_utf8(plain).map_err(|_| rustpal_core::SecretError::Open.into())
    }

    /// The latest tries, newest first.
    pub async fn deliveries(&self, id: i64, limit: i64) -> Result<Vec<Delivery>> {
        let rows = sqlx::query!(
            r#"SELECT id, event, status, error, duration_ms,
                to_char(at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS "at!"
            FROM webhook_delivery WHERE webhook_id = $1 ORDER BY at DESC, id DESC LIMIT $2"#,
            id,
            limit
        )
        .fetch_all(&self.db)
        .await?;
        Ok(rows
            .into_iter()
            .map(|row| Delivery {
                id: row.id,
                event: row.event,
                status: row.status,
                error: row.error,
                duration_ms: row.duration_ms,
                at: row.at,
            })
            .collect())
    }

    pub(crate) async fn record(
        &self,
        id: i64,
        body: &serde_json::Value,
        status: Option<i32>,
        error: Option<&str>,
        duration_ms: i32,
    ) -> Result<()> {
        sqlx::query!(
            "INSERT INTO webhook_delivery (webhook_id, event, status, error, duration_ms)
            VALUES ($1, $2, $3, $4, $5)",
            id,
            Json(body) as _,
            status,
            error,
            duration_ms
        )
        .execute(&self.db)
        .await?;
        Ok(())
    }
}
