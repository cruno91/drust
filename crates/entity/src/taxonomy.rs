use std::collections::BTreeMap;

use rustpal_auth::{AccountPermissions, Permission, PermissionId};
use rustpal_cache::invalidate;
use rustpal_core::{Access, EntityId};
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;

use crate::{
    Content, Error, Fields, Result, config, content::LANGCODE, content_type::id_error,
    create_entity, enqueue_reindex_nodes, referring_nodes, update_entity,
};

pub const ADMINISTER_TAXONOMY: PermissionId = PermissionId::new("administer taxonomy");

pub(crate) const VOCABULARY_PREFIX: &str = "vocabulary.";
const MANAGE_TERMS: &str = "manage terms in ";

/// A set of terms, such as tags.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Vocabulary {
    pub id: String,
    pub label: String,
}

/// A word that content can be labelled with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Term {
    pub id: EntityId,
    pub vocabulary: String,
    pub name: String,
}

impl Term {
    /// Where content with this term is listed.
    pub fn url(&self) -> String {
        format!("/taxonomy/{}", self.id)
    }

    /// The tag to invalidate when this term changes.
    pub fn cache_tag(&self) -> String {
        format!("term:{}", self.id)
    }
}

impl Vocabulary {
    pub fn check(&self) -> Result<()> {
        let mut errors = BTreeMap::new();
        if let Some(error) = id_error(&self.id) {
            errors.insert("id".into(), error.into());
        }
        if self.label.trim().is_empty() {
            errors.insert("label".into(), "Enter a name.".into());
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(Error::Invalid(errors))
        }
    }

    /// Whether the account may add, rename and delete terms.
    pub fn manage_access(&self, permissions: &AccountPermissions) -> Access {
        permissions
            .check(&ADMINISTER_TAXONOMY)
            .or(permissions.check(&manage_terms(&self.id)))
    }
}

pub(crate) fn manage_terms(vocabulary: &str) -> PermissionId {
    format!("{MANAGE_TERMS}{vocabulary}").into()
}

/// Whether the account may manage the terms of any vocabulary.
pub fn can_manage_terms(permissions: &AccountPermissions) -> bool {
    permissions.has(&ADMINISTER_TAXONOMY)
        || permissions.has_any(|permission| permission.as_str().starts_with(MANAGE_TERMS))
}

pub(crate) fn permissions(vocabularies: &[Vocabulary]) -> Vec<Permission> {
    let define = |id, title, restricted| Permission {
        id,
        title,
        provider: "taxonomy".into(),
        restricted,
    };
    let terms = vocabularies.iter().map(|vocabulary| {
        let title = format!("{}: manage terms", vocabulary.label);
        define(manage_terms(&vocabulary.id), title, false)
    });
    [define(
        ADMINISTER_TAXONOMY,
        "Manage vocabularies and all terms".into(),
        true,
    )]
    .into_iter()
    .chain(terms)
    .collect()
}

impl Content {
    pub async fn vocabularies(&self) -> Result<Vec<Vocabulary>> {
        config::list(&self.db, VOCABULARY_PREFIX).await
    }

    pub async fn vocabulary(&self, id: &str) -> Result<Vocabulary> {
        config::get(&self.db, &format!("{VOCABULARY_PREFIX}{id}"))
            .await?
            .ok_or(Error::NotFound)
    }

    pub async fn create_vocabulary(&self, vocabulary: &Vocabulary) -> Result<()> {
        vocabulary.check()?;
        let mut db = self.db.acquire().await?;
        config::create(
            &mut db,
            &format!("{VOCABULARY_PREFIX}{}", vocabulary.id),
            vocabulary,
        )
        .await
    }

    /// The vocabulary's terms by name.
    pub async fn terms(&self, vocabulary: &str) -> Result<Vec<Term>> {
        let rows = sqlx::query!(
            "SELECT entity.id, title FROM entity
            JOIN revision_translation ON revision_id = current_revision AND langcode = $1
            WHERE entity_type = 'term' AND bundle = $2 ORDER BY lower(title)",
            LANGCODE,
            vocabulary
        )
        .fetch_all(&self.db)
        .await?;
        let terms = rows.into_iter().map(|row| Term {
            id: EntityId(row.id),
            vocabulary: vocabulary.to_owned(),
            name: row.title,
        });
        Ok(terms.collect())
    }

    pub async fn term(&self, id: EntityId) -> Result<Term> {
        self.terms_by_id(&[id.0])
            .await?
            .pop()
            .ok_or(Error::NotFound)
    }

    pub async fn terms_by_id(&self, ids: &[i64]) -> Result<Vec<Term>> {
        let rows = sqlx::query!(
            "SELECT entity.id, bundle, title FROM entity
            JOIN revision_translation ON revision_id = current_revision AND langcode = $1
            WHERE entity_type = 'term' AND entity.id = ANY($2)",
            LANGCODE,
            ids
        )
        .fetch_all(&self.db)
        .await?;
        let terms = rows.into_iter().map(|row| Term {
            id: EntityId(row.id),
            vocabulary: row.bundle,
            name: row.title,
        });
        Ok(terms.collect())
    }

    pub async fn add_term(&self, vocabulary: &Vocabulary, name: &str) -> Result<EntityId> {
        let mut tx = self.db.begin().await?;
        let id = insert_term(&mut tx, &vocabulary.id, name).await?;
        tx.commit().await?;
        Ok(id)
    }

    pub async fn rename_term(&self, term: &Term, name: &str) -> Result<()> {
        let mut tx = self.db.begin().await?;
        let name = check_name(&mut tx, &term.vocabulary, name, Some(term.id)).await?;
        update_entity(&mut tx, term.id, &name, &Fields::new()).await?;
        // The names of terms are searchable, in the content that has them.
        let nodes = referring_nodes(&mut tx, term.id.0).await?;
        enqueue_reindex_nodes(&mut tx, &nodes).await?;
        invalidate(&mut tx, &[term.cache_tag()]).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Deletes the term. Content that had it keeps everything else.
    pub async fn delete_term(&self, term: &Term) -> Result<()> {
        let mut tx = self.db.begin().await?;
        // Waits for saves that have the term, and keeps new ones from using its
        // name until this is done, so that none is missed below.
        sqlx::query!(
            "SELECT revision_id FROM revision_translation
            JOIN entity ON revision_id = current_revision WHERE entity.id = $1
            FOR UPDATE OF revision_translation",
            term.id.0
        )
        .fetch_all(&mut *tx)
        .await?;
        let nodes = referring_nodes(&mut tx, term.id.0).await?;
        sqlx::query!(
            "DELETE FROM entity WHERE id = $1 AND entity_type = 'term'",
            term.id.0
        )
        .execute(&mut *tx)
        .await?;
        enqueue_reindex_nodes(&mut tx, &nodes).await?;
        invalidate(&mut tx, &[term.cache_tag()]).await?;
        tx.commit().await?;
        Ok(())
    }
}

/// Adds a term as part of a larger change.
pub async fn insert_term(db: &mut PgConnection, vocabulary: &str, name: &str) -> Result<EntityId> {
    let name = check_name(db, vocabulary, name, None).await?;
    Ok(create_entity(db, "term", vocabulary, None, &name, &Fields::new()).await?)
}

/// Returns the name to store, if no other term in the vocabulary has it.
async fn check_name(
    db: &mut PgConnection,
    vocabulary: &str,
    name: &str,
    term: Option<EntityId>,
) -> Result<String> {
    let name = name.trim();
    if name.is_empty() {
        return Err(Error::invalid("name", "Enter a name."));
    }
    // Other changes to this vocabulary's terms wait until this one is saved.
    sqlx::query!(
        "SELECT name FROM config WHERE name = $1 FOR UPDATE",
        format!("{VOCABULARY_PREFIX}{vocabulary}")
    )
    .fetch_optional(&mut *db)
    .await?
    .ok_or(Error::NotFound)?;
    let taken = sqlx::query_scalar!(
        r#"SELECT EXISTS (
            SELECT FROM entity
            JOIN revision_translation ON revision_id = current_revision AND langcode = $1
            WHERE entity_type = 'term' AND bundle = $2 AND lower(title) = lower($3)
                AND entity.id IS DISTINCT FROM $4
        ) AS "taken!""#,
        LANGCODE,
        vocabulary,
        name,
        term.map(|id| id.0)
    )
    .fetch_one(db)
    .await?;
    if taken {
        Err(Error::invalid("name", "This term already exists."))
    } else {
        Ok(name.into())
    }
}
