use std::sync::Arc;

use rustpal_auth::{Permission, PermissionId, PermissionRegistry};
use rustpal_cache::invalidate;
use rustpal_entity::{Content, Error, Result, id_error, path_error};
use sqlx::{PgPool, types::Json};

use crate::View;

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
        let views = sqlx::query_scalar!(
            r#"SELECT data AS "data: Json<View>" FROM config
            WHERE starts_with(name, $1) ORDER BY name"#,
            PREFIX
        )
        .fetch_all(&self.db)
        .await?;
        Ok(views.into_iter().map(|Json(view)| view).collect())
    }

    pub async fn get(&self, id: &str) -> Result<View> {
        sqlx::query_scalar!(
            r#"SELECT data AS "data: Json<View>" FROM config WHERE name = $1"#,
            format!("{PREFIX}{id}")
        )
        .fetch_optional(&self.db)
        .await?
        .map(|Json(view)| view)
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

    /// Checks what an unfinished view lists, so that it can be previewed.
    pub async fn check_query(&self, view: &View) -> Result<()> {
        let errors = view.query_errors(&self.content).await?;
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
        let mut errors = view.query_errors(&self.content).await?;
        if let Some(error) = id_error(&view.id) {
            errors.insert("id".into(), error.into());
        } else if original.is_some_and(|original| original.id != view.id) {
            errors.insert("id".into(), "The ID cannot be changed.".into());
        }
        if view.label.trim().is_empty() {
            errors.insert("label".into(), "Enter a name.".into());
        }
        if let Some(error) = path_error(&view.path) {
            errors.insert("path".into(), error.into());
        }
        let known = |id: &String| permissions.contains(&PermissionId::from(id.clone()));
        if !view.permission.as_ref().is_none_or(known) {
            errors.insert("permission".into(), "Choose a permission.".into());
        }
        if !errors.is_empty() {
            return Err(Error::Invalid(errors));
        }

        let name = format!("{PREFIX}{}", view.id);
        let mut tx = self.db.begin().await?;
        if let Some(original) = original {
            let Json(current) = sqlx::query_scalar!(
                r#"SELECT data AS "data: Json<View>" FROM config WHERE name = $1 FOR UPDATE"#,
                name
            )
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(Error::NotFound)?;
            if current != *original {
                return Err(Error::Conflict);
            }
            sqlx::query!(
                "UPDATE config SET data = $2 WHERE name = $1",
                name,
                Json(view) as _
            )
            .execute(&mut *tx)
            .await?;
        } else {
            let added = sqlx::query!(
                "INSERT INTO config (name, data) VALUES ($1, $2) ON CONFLICT DO NOTHING",
                name,
                Json(view) as _
            )
            .execute(&mut *tx)
            .await?;
            if added.rows_affected() == 0 {
                return Err(Error::invalid("id", "Another view already has this ID."));
            }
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
        sqlx::query!(
            "DELETE FROM config WHERE name = $1",
            format!("{PREFIX}{id}")
        )
        .execute(&mut *tx)
        .await?;
        sqlx::query!("DELETE FROM path_alias WHERE view = $1", id)
            .execute(&mut *tx)
            .await?;
        invalidate(&mut tx, &[format!("view:{id}")]).await?;
        tx.commit().await?;
        Ok(())
    }
}
