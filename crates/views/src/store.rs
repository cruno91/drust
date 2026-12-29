use std::sync::Arc;

use rustpal_auth::{Permission, PermissionId, PermissionRegistry};
use rustpal_cache::invalidate;
use rustpal_entity::{Content, Error, Result, config};
use sqlx::PgPool;

use crate::{ExposedKind, Known, View};

pub const ADMINISTER_VIEWS: PermissionId = PermissionId::new("administer views");

const PREFIX: &str = "view.";

pub fn permissions() -> Vec<Permission> {
    vec![Permission {
        id: ADMINISTER_VIEWS,
        title: "Manage views".into(),
        provider: "views".into(),
        restricted: true,
    }]
}

/// Stores views and runs them.
#[derive(Clone)]
pub struct Views {
    pub(crate) db: PgPool,
    pub(crate) content: Arc<Content>,
}

impl Views {
    pub fn new(db: PgPool, content: Arc<Content>) -> Self {
        Self { db, content }
    }

    pub async fn list(&self) -> Result<Vec<View>> {
        config::list(&self.db, PREFIX).await
    }

    pub async fn get(&self, id: &str) -> Result<View> {
        config::get(&self.db, &format!("{PREFIX}{id}"))
            .await?
            .ok_or(Error::NotFound)
    }

    pub async fn at_path(&self, path: &str) -> Result<View> {
        let id = sqlx::query_scalar!("SELECT view FROM path_alias WHERE alias = $1", path)
            .fetch_optional(&self.db)
            .await?
            .flatten()
            .ok_or(Error::NotFound)?;
        self.get(&id).await
    }

    /// Loads what the view can use, and passes it to `check`.
    pub(crate) async fn with_known<T>(
        &self,
        view: &View,
        check: impl FnOnce(&Known<'_>) -> T,
    ) -> Result<T> {
        let terms: Vec<_> = view.terms().map(|term| term.0).collect();
        let terms = self.content.terms_by_id(&terms).await?;
        Ok(check(&Known {
            field_types: &self.content.field_types,
            types: &self.content.types().await?,
            terms: &terms.iter().map(|term| term.id).collect::<Vec<_>>(),
            reserved_paths: &self.content.reserved_paths,
        }))
    }

    /// Checks what an unfinished view lists, so that it can be previewed.
    pub async fn check_query(&self, view: &View) -> Result<()> {
        let errors = self
            .with_known(view, |known| view.query_errors(known))
            .await?;
        if errors.is_empty() {
            Ok(())
        } else {
            Err(Error::Invalid(errors))
        }
    }

    /// Creates a view, or changes `original`: the version that was edited.
    pub async fn save(
        &self,
        original: Option<&View>,
        view: &View,
        permissions: &PermissionRegistry,
    ) -> Result<()> {
        let mut errors = self
            .with_known(view, |known| view.errors(known, permissions))
            .await?;
        let vocabularies = self.content.vocabularies().await?;
        for (index, exposed) in view.exposed.iter().enumerate() {
            if let ExposedKind::Term { vocabulary } = &exposed.kind
                && !vocabularies.iter().any(|known| known.id == *vocabulary)
            {
                errors.insert(format!("exposed.{index}"), "Choose a vocabulary.".into());
            }
        }
        if original.is_some_and(|original| original.id != view.id) {
            errors.insert("id".into(), "The ID cannot be changed.".into());
        }
        if !errors.is_empty() {
            return Err(Error::Invalid(errors));
        }

        let name = format!("{PREFIX}{}", view.id);
        let mut tx = self.db.begin().await?;
        // Locked, so that the content type is not deleted before the view is saved.
        if let Some(content_type) = &view.content_type {
            sqlx::query_scalar!(
                "SELECT name FROM config WHERE name = $1 FOR SHARE",
                format!("content_type.{content_type}")
            )
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(|| Error::invalid("content_type", "Choose a content type."))?;
        }
        match original {
            Some(original) => config::update(&mut tx, &name, original, view).await?,
            None => config::create(&mut tx, &name, view).await?,
        }

        sqlx::query!("DELETE FROM path_alias WHERE view = $1", view.id)
            .execute(&mut *tx)
            .await?;
        let added = sqlx::query!(
            "INSERT INTO path_alias (alias, view) VALUES ($1, $2) ON CONFLICT (alias) DO NOTHING",
            view.path,
            view.id
        )
        .execute(&mut *tx)
        .await?;
        if added.rows_affected() == 0 {
            return Err(Error::invalid(
                "path",
                "Something else already uses this path.",
            ));
        }
        invalidate(&mut tx, &[format!("view:{}", view.id)]).await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn delete(&self, id: &str) -> Result<()> {
        let mut tx = self.db.begin().await?;
        config::delete(&mut tx, &format!("{PREFIX}{id}")).await?;
        sqlx::query!("DELETE FROM path_alias WHERE view = $1", id)
            .execute(&mut *tx)
            .await?;
        invalidate(&mut tx, &[format!("view:{id}")]).await?;
        tx.commit().await?;
        Ok(())
    }
}
