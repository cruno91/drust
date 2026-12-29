//! Links that show the newest version of a node to people outside the site.

use rustpal_auth::{Account, AccountPermissions, Roles, User, UserId, hash_token, new_token};
use rustpal_core::EntityId;

use crate::{Content, Error, Node, Operation, Result};

/// The longest a link can work, in days.
pub const MAX_DAYS: i64 = 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewKind {
    /// Sent to a reviewer.
    Share,
    /// Opened by the editor, for the page of a separate frontend.
    Headless,
}

impl PreviewKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Share => "share",
            Self::Headless => "headless",
        }
    }
}

/// A link that works. The token itself is not stored, so it cannot be shown
/// again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewLink {
    pub id: i64,
    pub by: Option<String>,
    /// Unix time.
    pub created: i64,
    pub expires: i64,
    pub headless: bool,
}

impl Content {
    /// Makes a link that works for `hours` hours and returns its token. It
    /// needs the right to edit the node.
    pub async fn create_preview_link(
        &self,
        node: &Node,
        hours: i64,
        kind: PreviewKind,
        account: &Account,
        permissions: &AccountPermissions,
    ) -> Result<String> {
        let Some(EntityId(id)) = node.id else {
            return Err(Error::NotFound);
        };
        if !node
            .access(Operation::Update, account, permissions)
            .is_allowed()
        {
            return Err(Error::Denied);
        }
        if !(1..=MAX_DAYS * 24).contains(&hours) {
            return Err(Error::invalid(
                "days",
                format!("Choose between 1 and {MAX_DAYS} days."),
            ));
        }
        let token = new_token();
        sqlx::query!(
            "INSERT INTO preview_link (token_hash, entity_id, created_by, kind, expires_at)
            VALUES ($1, $2, $3, $4, now() + $5 * interval '1 hour')",
            hash_token(&token),
            id,
            account.id().map(|user| user.0),
            kind.as_str(),
            hours as f64
        )
        .execute(&self.db)
        .await?;
        Ok(token)
    }

    /// The links of a node that still work, newest first.
    pub async fn preview_links(&self, node: &Node) -> Result<Vec<PreviewLink>> {
        let Some(EntityId(id)) = node.id else {
            return Ok(vec![]);
        };
        let rows = sqlx::query!(
            r#"SELECT preview_link.id, kind, users.name AS "by?",
                extract(epoch FROM preview_link.created_at)::bigint AS "created!",
                extract(epoch FROM expires_at)::bigint AS "expires!"
            FROM preview_link LEFT JOIN users ON users.id = created_by
            WHERE entity_id = $1 AND revoked_at IS NULL AND expires_at > now()
            ORDER BY preview_link.id DESC LIMIT 50"#,
            id
        )
        .fetch_all(&self.db)
        .await?;
        Ok(rows
            .into_iter()
            .map(|row| PreviewLink {
                id: row.id,
                by: row.by,
                created: row.created,
                expires: row.expires,
                headless: row.kind == "headless",
            })
            .collect())
    }

    /// Stops a link from working.
    pub async fn revoke_preview_link(
        &self,
        node: &Node,
        link: i64,
        account: &Account,
        permissions: &AccountPermissions,
    ) -> Result<()> {
        let Some(EntityId(id)) = node.id else {
            return Err(Error::NotFound);
        };
        if !node
            .access(Operation::Update, account, permissions)
            .is_allowed()
        {
            return Err(Error::Denied);
        }
        let revoked = sqlx::query!(
            "UPDATE preview_link SET revoked_at = now()
            WHERE id = $1 AND entity_id = $2 AND revoked_at IS NULL",
            link,
            id
        )
        .execute(&self.db)
        .await?;
        if revoked.rows_affected() == 0 {
            return Err(Error::NotFound);
        }
        Ok(())
    }

    /// The newest version of the node that the token is for. A token that is
    /// unknown, expired or revoked gives nothing, whichever it is.
    pub async fn preview(&self, token: &str) -> Result<Option<Node>> {
        let link = sqlx::query!(
            "SELECT entity_id, created_by FROM preview_link
            WHERE token_hash = $1 AND revoked_at IS NULL AND expires_at > now()",
            hash_token(token)
        )
        .fetch_optional(&self.db)
        .await?;
        let Some(link) = link else {
            return Ok(None);
        };
        let Some(node) = self.load(EntityId(link.entity_id)).await? else {
            return Ok(None);
        };
        // The link works only while whoever made it could still make it.
        let Some(creator) = link.created_by else {
            return Ok(None);
        };
        let Some(account) = User::active_account(&self.db, UserId(creator))
            .await
            .map_err(|_| Error::Denied)?
        else {
            return Ok(None);
        };
        let permissions = {
            let mut connection = self.db.acquire().await?;
            Roles::load(&mut connection)
                .await
                .map_err(|_| Error::Denied)?
                .permissions_for(&account)
        };
        if !node
            .access(Operation::Update, &account, &permissions)
            .is_allowed()
        {
            return Ok(None);
        }
        let content_type = self.content_type(&node.content_type).await?;
        if content_type.workflow.is_some() {
            Ok(Some(self.latest(node).await?))
        } else {
            Ok(Some(node))
        }
    }

    /// Checks a node that is not saved, such as one that is shown in a preview,
    /// the way saving would: what is wrong is returned by form field.
    pub async fn check_unsaved(&self, node: &Node) -> Result<()> {
        let content_type = self.content_type(&node.content_type).await?;
        let mut node = node.clone();
        node.title = node.title.trim().to_owned();
        for values in node.fields.values_mut() {
            values.retain(|value| !value.is_blank());
        }
        content_type.validate_node(&node, &self.field_types, &self.reserved_paths)
    }

    /// Forgets links that stopped working.
    pub async fn clean_preview_links(&self) -> Result<()> {
        sqlx::query!(
            "DELETE FROM preview_link
            WHERE expires_at < now() - interval '1 day' OR revoked_at < now() - interval '1 day'"
        )
        .execute(&self.db)
        .await?;
        Ok(())
    }
}

/// The address of a preview on a separate frontend: `template` is the
/// `preview_url` of the content type. The token and the path are encoded, so
/// that neither can change the shape of the address.
pub fn preview_address(template: &str, token: &str, path: &str) -> String {
    fn encode(text: &str) -> String {
        let mut encoded = String::new();
        for byte in text.bytes() {
            if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~' | b'/') {
                encoded.push(char::from(byte));
            } else {
                encoded.push_str(&format!("%{byte:02X}"));
            }
        }
        encoded
    }
    template
        .replace("{token}", &encode(token))
        .replace("{path}", &encode(path.trim_start_matches('/')))
}

#[cfg(test)]
mod tests {
    use super::preview_address;

    #[test]
    fn the_token_and_the_path_are_encoded_into_a_preview_address() {
        assert_eq!(
            preview_address(
                "https://site.example/{path}?t={token}",
                "a b&c",
                "/news/my page"
            ),
            "https://site.example/news/my%20page?t=a%20b%26c"
        );
    }
}
