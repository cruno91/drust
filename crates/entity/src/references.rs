use rustpal_core::{EntityId, FieldValue};
use sqlx::PgConnection;

use crate::{
    Content, ContentType, FieldDefinition, Fields, LANGCODE, Result, Term,
    field_types::{MEDIA, TERM},
};

/// What fields refer to, as far as it still exists.
#[derive(Debug, Default)]
pub struct References {
    pub terms: Vec<Term>,
    pub media: Vec<EntityId>,
}

impl References {
    /// Whether the value is something that the field can refer to.
    pub(crate) fn allow(&self, field: &FieldDefinition, value: &FieldValue) -> bool {
        match (field.field_type.as_str(), value) {
            (TERM, FieldValue::Ref(id)) => self
                .terms
                .iter()
                .any(|term| term.id == *id && field.vocabulary.as_ref() == Some(&term.vocabulary)),
            (MEDIA, FieldValue::Ref(id)) => self.media.contains(id),
            _ => true,
        }
    }
}

impl Content {
    pub(crate) async fn references(&self, fields: &Fields) -> Result<References> {
        let ids: Vec<_> = fields
            .values()
            .flatten()
            .filter_map(|value| match value {
                FieldValue::Ref(id) => Some(id.0),
                _ => None,
            })
            .collect();
        if ids.is_empty() {
            return Ok(References::default());
        }
        let media = sqlx::query_scalar!(
            "SELECT id FROM entity WHERE entity_type = 'media' AND id = ANY($1)",
            &ids
        )
        .fetch_all(&self.db)
        .await?;
        Ok(References {
            terms: self.terms_by_id(&ids).await?,
            media: media.into_iter().map(EntityId).collect(),
        })
    }
}

/// Records what content refers to: one node, or every node of the type.
pub(crate) async fn index_references(
    db: &mut PgConnection,
    content_type: &ContentType,
    node: Option<i64>,
) -> Result<()> {
    let mut names = Vec::new();
    let mut kinds = Vec::new();
    let mut vocabularies = Vec::new();
    for field in &content_type.fields {
        if matches!(field.field_type.as_str(), TERM | MEDIA) {
            names.push(field.name.clone());
            kinds.push(field.field_type.clone());
            vocabularies.push(field.term_vocabulary().map(str::to_owned));
        }
    }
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
        SELECT DISTINCT node.id, field.name, target.id
        FROM entity AS node
        JOIN revision_translation ON revision_id = node.current_revision AND langcode = $1
        CROSS JOIN unnest($2::text[], $3::text[], $4::text[]) AS field (name, kind, vocabulary)
        CROSS JOIN jsonb_array_elements(fields -> field.name) AS item
        JOIN entity AS target ON target.entity_type = field.kind
            AND target.bundle = coalesce(field.vocabulary, target.bundle)
            AND target.id = CASE WHEN item ->> 'type' = 'ref' THEN (item ->> 'value')::bigint END
        WHERE node.entity_type = 'node' AND node.bundle = $5
            AND ($6::bigint IS NULL OR node.id = $6)",
        LANGCODE,
        &names,
        &kinds,
        &vocabularies as &[Option<String>],
        content_type.id,
        node
    )
    .execute(db)
    .await?;
    Ok(())
}
