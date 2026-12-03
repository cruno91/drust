use std::collections::BTreeMap;

use rustpal_auth::{AccountPermissions, Permission, PermissionId};
use rustpal_cache::invalidate;
use rustpal_core::{Access, EntityId, FieldValue};
use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, types::Json};

use crate::{
    Content, ContentType, Error, Fields, Result,
    content::LANGCODE,
    content_type::{ID_HELP, is_machine_name},
};

pub const ADMINISTER_TAXONOMY: PermissionId = PermissionId::new("administer taxonomy");

const VOCABULARY_PREFIX: &str = "vocabulary.";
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
    /// The tag to invalidate when this term changes.
    pub fn cache_tag(&self) -> String {
        format!("term:{}", self.id)
    }
}

impl Vocabulary {
    /// Whether the account may add, rename and delete terms.
    pub fn manage_access(&self, permissions: &AccountPermissions) -> Access {
        permissions
            .check(&ADMINISTER_TAXONOMY)
            .or(permissions.check(&manage_terms(&self.id)))
    }
}

fn manage_terms(vocabulary: &str) -> PermissionId {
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
        let vocabularies = sqlx::query_scalar!(
            r#"SELECT data AS "data: Json<Vocabulary>" FROM config
            WHERE starts_with(name, $1) ORDER BY name"#,
            VOCABULARY_PREFIX
        )
        .fetch_all(&self.db)
        .await?;
        Ok(vocabularies
            .into_iter()
            .map(|Json(vocabulary)| vocabulary)
            .collect())
    }

    pub async fn vocabulary(&self, id: &str) -> Result<Vocabulary> {
        let vocabularies = self.vocabularies().await?;
        vocabularies
            .into_iter()
            .find(|vocabulary| vocabulary.id == id)
            .ok_or(Error::NotFound)
    }

    pub async fn create_vocabulary(&self, vocabulary: &Vocabulary) -> Result<()> {
        let mut errors = BTreeMap::new();
        if !is_machine_name(&vocabulary.id) {
            errors.insert("id".into(), ID_HELP.into());
        }
        if vocabulary.label.trim().is_empty() {
            errors.insert("label".into(), "Enter a name.".into());
        }
        if !errors.is_empty() {
            return Err(Error::Invalid(errors));
        }
        let result = sqlx::query!(
            "INSERT INTO config (name, data) VALUES ($1, $2) ON CONFLICT DO NOTHING",
            format!("{VOCABULARY_PREFIX}{}", vocabulary.id),
            Json(vocabulary) as _
        )
        .execute(&self.db)
        .await?;
        if result.rows_affected() == 0 {
            return Err(Error::invalid(
                "id",
                "Another vocabulary already has this ID.",
            ));
        }
        Ok(())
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

    async fn terms_by_id(&self, ids: &[i64]) -> Result<Vec<Term>> {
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

    /// The terms that the fields refer to and that still exist.
    pub(crate) async fn referenced_terms(&self, fields: &Fields) -> Result<Vec<Term>> {
        let ids: Vec<_> = fields
            .values()
            .flatten()
            .filter_map(|value| match value {
                FieldValue::Ref(id) => Some(id.0),
                _ => None,
            })
            .collect();
        if ids.is_empty() {
            Ok(vec![])
        } else {
            self.terms_by_id(&ids).await
        }
    }

    pub async fn add_term(&self, vocabulary: &Vocabulary, name: &str) -> Result<EntityId> {
        let mut tx = self.db.begin().await?;
        let name = check_name(&mut tx, &vocabulary.id, name, None).await?;
        let id = sqlx::query_scalar!(
            "INSERT INTO entity (entity_type, bundle) VALUES ('term', $1) RETURNING id",
            vocabulary.id
        )
        .fetch_one(&mut *tx)
        .await?;
        let revision = sqlx::query_scalar!(
            "INSERT INTO revision (entity_id) VALUES ($1) RETURNING id",
            id
        )
        .fetch_one(&mut *tx)
        .await?;
        sqlx::query!(
            "INSERT INTO revision_translation (revision_id, langcode, title, published, fields)
            VALUES ($1, $2, $3, true, '{}')",
            revision,
            LANGCODE,
            name
        )
        .execute(&mut *tx)
        .await?;
        sqlx::query!(
            "UPDATE entity SET current_revision = $2 WHERE id = $1",
            id,
            revision
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(EntityId(id))
    }

    pub async fn rename_term(&self, term: &Term, name: &str) -> Result<()> {
        let mut tx = self.db.begin().await?;
        let name = check_name(&mut tx, &term.vocabulary, name, Some(term.id)).await?;
        sqlx::query!(
            "UPDATE revision_translation SET title = $1
            FROM entity WHERE revision_id = current_revision AND entity.id = $2 AND langcode = $3",
            name,
            term.id.0,
            LANGCODE
        )
        .execute(&mut *tx)
        .await?;
        invalidate(&mut tx, &[term.cache_tag()]).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Deletes the term. Content that had it keeps everything else.
    pub async fn delete_term(&self, term: &Term) -> Result<()> {
        let mut tx = self.db.begin().await?;
        sqlx::query!(
            "DELETE FROM entity WHERE id = $1 AND entity_type = 'term'",
            term.id.0
        )
        .execute(&mut *tx)
        .await?;
        invalidate(&mut tx, &[term.cache_tag()]).await?;
        tx.commit().await?;
        Ok(())
    }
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

/// Records which terms content refers to: one node, or every node of the type.
pub(crate) async fn index_terms(
    db: &mut PgConnection,
    content_type: &ContentType,
    node: Option<i64>,
) -> Result<()> {
    let (names, vocabularies): (Vec<_>, Vec<_>) = content_type
        .fields
        .iter()
        .filter_map(|field| Some((field.name.clone(), field.term_vocabulary()?.to_owned())))
        .unzip();
    sqlx::query!(
        "DELETE FROM entity_ref USING entity
        WHERE entity_id = entity.id AND entity_type = 'node' AND bundle = $1
            AND ($2::bigint IS NULL OR entity.id = $2)",
        content_type.id,
        node
    )
    .execute(&mut *db)
    .await?;
    sqlx::query!(
        "INSERT INTO entity_ref (entity_id, field, target_id)
        SELECT DISTINCT node.id, field.name, term.id
        FROM entity AS node
        JOIN revision_translation ON revision_id = node.current_revision AND langcode = $1
        CROSS JOIN unnest($2::text[], $3::text[]) AS field (name, vocabulary)
        CROSS JOIN jsonb_array_elements(fields -> field.name) AS item
        JOIN entity AS term ON term.entity_type = 'term' AND term.bundle = field.vocabulary
            AND term.id = CASE WHEN item ->> 'type' = 'ref' THEN (item ->> 'value')::bigint END
        WHERE node.entity_type = 'node' AND node.bundle = $4
            AND ($5::bigint IS NULL OR node.id = $5)",
        LANGCODE,
        &names,
        &vocabularies,
        content_type.id,
        node
    )
    .execute(db)
    .await?;
    Ok(())
}
