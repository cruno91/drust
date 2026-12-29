use rustpal_auth::UserId;
use rustpal_cache::invalidate;
use rustpal_core::{EntityId, is_safe_url};
use sqlx::PgConnection;

use crate::{Content, Error, Result};

/// A redirect as it is listed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Redirect {
    pub source: String,
    /// Where it leads: a path, or an address of another site.
    pub target: String,
    /// Whether it leads to content, wherever that is now.
    pub to_content: bool,
    pub status: u16,
    /// Made by a change of path, not by an administrator.
    pub automatic: bool,
}

/// Where a visitor is sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolved {
    pub location: String,
    pub status: u16,
    /// The content the redirect leads to. Whoever follows it may need to be
    /// allowed to see it.
    pub content: Option<EntityId>,
}

/// The cache tag of answers that depend on the redirects.
pub const REDIRECT_TAG: &str = "redirects";

const STATUSES: [u16; 4] = [301, 302, 307, 308];

/// A path as it is stored: no query string or fragment, no trailing slash.
/// Fails for anything that is not a path of this site.
pub fn normalize_path(path: &str) -> Option<String> {
    let path = path.trim();
    let path = path.split(['?', '#']).next().unwrap_or_default();
    let path = if path.len() > 1 {
        path.trim_end_matches('/')
    } else {
        path
    };
    (path.len() > 1 && is_safe_url(path) && path.starts_with('/') && !path.contains("//"))
        .then(|| path.to_owned())
}

fn is_external(target: &str) -> bool {
    target.starts_with("https://") || target.starts_with("http://")
}

impl Content {
    /// Where an old path leads. For the page that is not found.
    pub async fn redirect_at(&self, path: &str) -> Result<Option<Resolved>> {
        let Some(path) = normalize_path(path) else {
            return Ok(None);
        };
        let row = sqlx::query!(
            "SELECT redirect.status, target_path, target_entity, path_alias.alias AS \"alias?\"
            FROM redirect
            LEFT JOIN path_alias ON path_alias.entity_id = redirect.target_entity
            WHERE source = $1",
            path
        )
        .fetch_optional(&self.db)
        .await?;
        Ok(row.map(|row| Resolved {
            content: row.target_entity.map(EntityId),
            location: match (row.target_path, row.alias, row.target_entity) {
                (Some(path), ..) => path,
                (None, Some(alias), _) => alias,
                (None, None, Some(id)) => format!("/node/{id}"),
                (None, None, None) => "/".to_owned(),
            },
            status: u16::try_from(row.status).unwrap_or(301),
        }))
    }

    /// One page of redirects, newest first, and how many there are.
    pub async fn redirects(&self, limit: i64, offset: i64) -> Result<(Vec<Redirect>, i64)> {
        let total = sqlx::query_scalar!("SELECT count(*) AS \"count!\" FROM redirect")
            .fetch_one(&self.db)
            .await?;
        let rows = sqlx::query!(
            "SELECT source, target_entity, target_path, status, automatic,
                path_alias.alias AS \"alias?\"
            FROM redirect
            LEFT JOIN path_alias ON path_alias.entity_id = redirect.target_entity
            ORDER BY created_at DESC, source LIMIT $1 OFFSET $2",
            limit,
            offset
        )
        .fetch_all(&self.db)
        .await?;
        let redirects = rows
            .into_iter()
            .map(|row| Redirect {
                source: row.source,
                to_content: row.target_path.is_none(),
                target: row.target_path.unwrap_or_else(|| {
                    row.alias.unwrap_or_else(|| {
                        format!("/node/{}", row.target_entity.unwrap_or_default())
                    })
                }),
                status: u16::try_from(row.status).unwrap_or(301),
                automatic: row.automatic,
            })
            .collect();
        Ok((redirects, total))
    }

    /// Adds a redirect by hand. `may_leave_site` is whether the person may
    /// send visitors to an address of another site.
    pub async fn add_redirect(
        &self,
        source: &str,
        target: &str,
        status: u16,
        author: Option<UserId>,
        may_leave_site: bool,
    ) -> Result<()> {
        let mut tx = self.db.begin().await?;
        let source = self.checked_source(&mut tx, source).await?;
        let target = target.trim();
        if target.chars().any(|c| c.is_control() || c.is_whitespace()) {
            return Err(Error::invalid(
                "target",
                "The address cannot contain spaces or control characters.",
            ));
        }
        if !STATUSES.contains(&status) {
            return Err(Error::invalid("status", "Choose how the redirect works."));
        }
        let (entity, path): (Option<i64>, Option<String>) = if is_external(target) {
            if !target.starts_with("https://") || !is_safe_url(target) {
                return Err(Error::invalid(
                    "target",
                    "Enter a path of this site, or an address that starts with https://.",
                ));
            }
            if !may_leave_site {
                return Err(Error::Denied);
            }
            (None, Some(target.to_owned()))
        } else {
            let Some(base) = normalize_path(target) else {
                return Err(Error::invalid(
                    "target",
                    "Enter a path of this site, such as /about.",
                ));
            };
            if base == source {
                return Err(Error::invalid(
                    "target",
                    "A redirect cannot lead to its own path.",
                ));
            }
            let chained = sqlx::query_scalar!(
                r#"SELECT EXISTS (SELECT FROM redirect WHERE source = $1) AS "chained!""#,
                base
            )
            .fetch_one(&mut *tx)
            .await?;
            if chained {
                return Err(Error::invalid(
                    "target",
                    "This path is itself redirected. Use the path it leads to.",
                ));
            }
            let content =
                sqlx::query_scalar!("SELECT entity_id FROM path_alias WHERE alias = $1", base)
                    .fetch_optional(&mut *tx)
                    .await?
                    .flatten();
            // A path that is not an alias is kept as it was typed, with its query.
            match content {
                Some(id) if target == base => (Some(id), None),
                _ => (None, Some(target.trim_end_matches('/').to_owned())),
            }
        };
        let leads_here = sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT FROM redirect WHERE target_path = $1) AS "leads!""#,
            source
        )
        .fetch_one(&mut *tx)
        .await?;
        if leads_here {
            return Err(Error::invalid(
                "source",
                "Another redirect already leads to this path.",
            ));
        }
        sqlx::query!(
            "INSERT INTO redirect (source, target_entity, target_path, status, created_by)
            VALUES ($1, $2, $3, $4, $5)",
            source,
            entity,
            path,
            i16::try_from(status).unwrap_or(301),
            author.map(|author| author.0)
        )
        .execute(&mut *tx)
        .await?;
        invalidate(&mut tx, &[REDIRECT_TAG.to_owned()]).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Whether `source` can be the old path of a redirect: a path that nothing
    /// of the site answers and no other redirect has.
    async fn checked_source(&self, db: &mut PgConnection, source: &str) -> Result<String> {
        let wrong = |message: &str| Error::invalid("source", message);
        let Some(source) = normalize_path(source).filter(|_| !source.contains(['?', '#'])) else {
            return Err(wrong("Enter a path of this site, such as /old-page."));
        };
        if self.reserved_paths.contains(&source) || source.starts_with("/api/") {
            return Err(wrong("A page of the site already has this path."));
        }
        let used = sqlx::query_scalar!(
            r#"SELECT (EXISTS (SELECT FROM path_alias WHERE alias = $1)
                OR EXISTS (SELECT FROM redirect WHERE source = $1)) AS "used!""#,
            source
        )
        .fetch_one(db)
        .await?;
        if used {
            return Err(wrong(
                "Content, a view or a redirect already has this path.",
            ));
        }
        Ok(source)
    }

    pub async fn delete_redirect(&self, source: &str) -> Result<()> {
        let mut tx = self.db.begin().await?;
        sqlx::query!("DELETE FROM redirect WHERE source = $1", source)
            .execute(&mut *tx)
            .await?;
        invalidate(&mut tx, &[REDIRECT_TAG.to_owned()]).await?;
        tx.commit().await?;
        Ok(())
    }
}

/// Lets content take `alias`, which a redirect may use. A redirect to the same
/// content only ends. A redirect that leads elsewhere is the business of whoever
/// manages redirects: for anyone else the path is refused, and for them the
/// redirect is replaced and the change is logged.
pub(crate) async fn claim(
    db: &mut PgConnection,
    alias: Option<&str>,
    node: i64,
    may_replace: bool,
    // Without it, nothing is replaced: it is only checked that it could be.
    replace_now: bool,
    actor: Option<UserId>,
) -> Result<()> {
    let Some(alias) = alias else {
        return Ok(());
    };
    let found = sqlx::query!(
        "SELECT target_entity, target_path FROM redirect
        WHERE source = $1 AND target_entity IS DISTINCT FROM $2
        FOR UPDATE",
        alias,
        node
    )
    .fetch_optional(&mut *db)
    .await?;
    let Some(found) = found else {
        return Ok(());
    };
    let target = found
        .target_path
        .or_else(|| found.target_entity.map(|id| format!("content {id}")))
        .unwrap_or_default();
    if !may_replace {
        // Nothing of where it leads: the editor may not be allowed to know.
        return Err(Error::invalid("alias", "A redirect uses this path."));
    }
    if !replace_now {
        return Ok(());
    }
    sqlx::query!("DELETE FROM redirect WHERE source = $1", alias)
        .execute(db)
        .await?;
    tracing::info!(
        target: "audit",
        user = actor.map(|user| user.0),
        source = alias,
        redirect_target = target,
        node,
        "redirect replaced by the path of content"
    );
    Ok(())
}

/// Called when the live path of content changes from `old` to `new`.
pub(crate) async fn path_changed(
    db: &mut PgConnection,
    node: i64,
    old: Option<&str>,
    new: Option<&str>,
) -> Result<()> {
    if old == new {
        return Ok(());
    }
    // Content at an old path ends a redirect from it.
    if let Some(new) = new {
        sqlx::query!("DELETE FROM redirect WHERE source = $1", new)
            .execute(&mut *db)
            .await?;
    }
    if let Some(old) = old {
        sqlx::query!(
            "INSERT INTO redirect (source, target_entity, automatic) VALUES ($1, $2, true)
            ON CONFLICT (source) DO UPDATE
            SET target_entity = $2, target_path = NULL, status = 301, automatic = true",
            old,
            node
        )
        .execute(&mut *db)
        .await?;
        // Redirects made by hand to the old path would become chains.
        sqlx::query!(
            "UPDATE redirect SET target_entity = $2, target_path = NULL WHERE target_path = $1",
            old,
            node
        )
        .execute(&mut *db)
        .await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_lose_their_query_and_trailing_slash() {
        assert_eq!(normalize_path("/a/b/?x=1#y").as_deref(), Some("/a/b"));
        assert_eq!(normalize_path("/a").as_deref(), Some("/a"));
    }

    #[test]
    fn paths_of_other_sites_are_not_paths() {
        for path in [
            "",
            "/",
            "//evil.com",
            "https://evil.com",
            "a/b",
            "/a//b",
            "/a b",
            "/a\\b",
        ] {
            assert_eq!(normalize_path(path), None, "{path}");
        }
    }
}
