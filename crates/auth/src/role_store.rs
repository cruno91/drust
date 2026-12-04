use sqlx::{PgConnection, PgPool};

use crate::{Grants, PermissionId, Result, Role, RoleId, Roles, account::ROLES_TAG};

impl Roles {
    pub async fn load(db: &mut PgConnection) -> Result<Self> {
        let rows = sqlx::query!(
            r#"SELECT id, label, is_admin,
                ARRAY(SELECT permission FROM role_permissions WHERE role_id = roles.id)
                    AS "permissions!"
            FROM roles"#
        )
        .fetch_all(db)
        .await?;

        let mut roles = Self::default();
        for row in rows {
            let id = RoleId::new(row.id)?;
            let grants = if row.is_admin {
                Grants::All
            } else {
                Grants::Only(
                    row.permissions
                        .into_iter()
                        .map(PermissionId::from)
                        .collect(),
                )
            };
            roles.roles.insert(
                id.clone(),
                Role {
                    id,
                    label: row.label,
                    grants,
                },
            );
        }
        Ok(roles)
    }

    /// Changes the stored roles. Nothing is saved if `change` fails.
    pub async fn update<T>(db: &PgPool, change: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        let mut tx = db.begin().await?;
        // Other updates wait, so they cannot overwrite this one. Reads do not.
        sqlx::query!("LOCK TABLE roles IN SHARE ROW EXCLUSIVE MODE")
            .execute(&mut *tx)
            .await?;
        let mut roles = Self::load(&mut tx).await?;
        let value = change(&mut roles)?;
        roles.store(&mut tx).await?;
        tx.commit().await?;
        Ok(value)
    }

    /// Replaces the stored roles, as part of a larger change.
    pub async fn store(&self, db: &mut PgConnection) -> Result<()> {
        let mut ids = Vec::new();
        let mut labels = Vec::new();
        let mut admins = Vec::new();
        let mut permission_roles = Vec::new();
        let mut permissions = Vec::new();
        for role in self.iter() {
            ids.push(role.id.to_string());
            labels.push(role.label.clone());
            admins.push(role.grants == Grants::All);
            if let Grants::Only(granted) = &role.grants {
                for permission in granted {
                    permission_roles.push(role.id.to_string());
                    permissions.push(permission.to_string());
                }
            }
        }

        sqlx::query!("DELETE FROM roles WHERE id <> ALL($1)", &ids)
            .execute(&mut *db)
            .await?;
        sqlx::query!(
            "INSERT INTO roles (id, label, is_admin)
            SELECT * FROM unnest($1::text[], $2::text[], $3::boolean[])
            ON CONFLICT (id) DO UPDATE
                SET label = excluded.label, is_admin = excluded.is_admin",
            &ids,
            &labels,
            &admins
        )
        .execute(&mut *db)
        .await?;
        sqlx::query!("DELETE FROM role_permissions")
            .execute(&mut *db)
            .await?;
        sqlx::query!(
            "INSERT INTO role_permissions (role_id, permission)
            SELECT * FROM unnest($1::text[], $2::text[])",
            &permission_roles,
            &permissions
        )
        .execute(&mut *db)
        .await?;
        rustpal_cache::invalidate(db, &[ROLES_TAG.to_owned()]).await?;
        Ok(())
    }
}
