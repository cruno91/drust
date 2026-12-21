use rustpal_core::{EntityId, FieldValue};
use sqlx::PgConnection;

use crate::{
    Content, ContentType, FieldDefinition, Fields, LANGCODE, Result, Term,
    field_types::{CONTENT, LIST, MEDIA, RICH_TEXT, TERM},
};

/// What fields refer to, as far as it still exists.
#[derive(Debug, Default)]
pub struct References {
    pub terms: Vec<Term>,
    pub media: Vec<EntityId>,
    /// Content that exists, with its content type.
    pub nodes: Vec<(EntityId, String)>,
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
            (CONTENT, FieldValue::Ref(id)) => self.nodes.iter().any(|(node, content_type)| {
                node == id
                    && (field.content_types.is_empty()
                        || field.content_types.contains(content_type))
            }),
            (LIST, _) => field.offers(value),
            _ => true,
        }
    }
}

impl References {
    /// Whether the value refers to content that exists, but of a type that the
    /// field does not allow.
    pub(crate) fn is_wrong_type(&self, field: &FieldDefinition, value: &FieldValue) -> bool {
        field.field_type == CONTENT
            && matches!(value, FieldValue::Ref(id) if self.nodes.iter().any(|(node, _)| node == id))
            && !self.allow(field, value)
    }
}

impl Content {
    pub(crate) async fn references(&self, fields: &Fields) -> Result<References> {
        let ids: Vec<_> = referenced_ids(fields).iter().map(|id| id.0).collect();
        if ids.is_empty() {
            return Ok(References::default());
        }
        let media = sqlx::query_scalar!(
            "SELECT id FROM entity WHERE entity_type = 'media' AND id = ANY($1)",
            &ids
        )
        .fetch_all(&self.db)
        .await?;
        let nodes = sqlx::query!(
            "SELECT id, bundle FROM entity WHERE entity_type = 'node' AND id = ANY($1)",
            &ids
        )
        .fetch_all(&self.db)
        .await?;
        Ok(References {
            nodes: nodes
                .into_iter()
                .map(|row| (EntityId(row.id), row.bundle))
                .collect(),
            terms: self.terms_by_id(&ids).await?,
            media: media.into_iter().map(EntityId).collect(),
        })
    }
}

/// Everything the fields refer to, including images in formatted text.
pub fn referenced_ids(fields: &Fields) -> Vec<EntityId> {
    let mut ids = Vec::new();
    for value in fields.values().flatten() {
        match value {
            FieldValue::Ref(id) => ids.push(*id),
            FieldValue::Html(html) => ids.extend(html.images()),
            _ => {}
        }
    }
    ids
}

/// Records what content refers to: one node, or every node of the type.
pub async fn index_references(
    db: &mut PgConnection,
    content_type: &ContentType,
    node: Option<i64>,
) -> Result<()> {
    let mut names = Vec::new();
    let mut kinds = Vec::new();
    let mut vocabularies = Vec::new();
    let mut formatted = Vec::new();
    for field in &content_type.fields {
        if matches!(field.field_type.as_str(), TERM | MEDIA | CONTENT) {
            names.push(field.name.clone());
            // The kind is the type of entity that is referred to.
            let kind = if field.field_type == CONTENT {
                "node"
            } else {
                &field.field_type
            };
            kinds.push(kind.to_owned());
            vocabularies.push(field.term_vocabulary().map(str::to_owned));
        } else if field.field_type == RICH_TEXT {
            formatted.push(field.name.clone());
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
            AND target.id <> node.id
        WHERE node.entity_type = 'node' AND node.bundle = $5
            AND ($6::bigint IS NULL OR node.id = $6)",
        LANGCODE,
        &names,
        &kinds,
        &vocabularies as &[Option<String>],
        content_type.id,
        node
    )
    .execute(&mut *db)
    .await?;
    sqlx::query!(
        r#"INSERT INTO entity_ref (entity_id, field, target_id)
        SELECT DISTINCT node.id, field, target.id
        FROM entity AS node
        JOIN revision_translation ON revision_id = node.current_revision AND langcode = $1
        CROSS JOIN unnest($2::text[]) AS field
        CROSS JOIN jsonb_array_elements(fields -> field) AS item
        CROSS JOIN regexp_matches(item ->> 'value', '<img data-media="([0-9]+)"', 'g') AS image
        JOIN entity AS target ON target.entity_type = 'media' AND target.id = image[1]::bigint
        WHERE node.entity_type = 'node' AND node.bundle = $3
            AND ($4::bigint IS NULL OR node.id = $4)"#,
        LANGCODE,
        &formatted,
        content_type.id,
        node
    )
    .execute(db)
    .await?;
    Ok(())
}
