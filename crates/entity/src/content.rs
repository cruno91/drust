use rustpal_auth::UserId;
use rustpal_cache::invalidate;
use rustpal_core::{Dispatcher, Entity, EntityId, FieldType, FieldValue, PluginRegistry};
use sqlx::{PgPool, types::Json};

use crate::{
    ContentType, Error, NODE_LIST_TAG, Node, Result, Term, field_types, node::Fields,
    taxonomy::index_terms,
};

/// Content is stored per language, but only this one can be edited so far.
pub(crate) const LANGCODE: &str = "en";

const TYPE_PREFIX: &str = "content_type.";

/// Sent before a node is validated and saved. Listeners may change the node.
pub struct NodePresave(pub Node);

/// A version of a node.
#[derive(Debug, Clone, PartialEq)]
pub struct Revision {
    pub id: i64,
    /// Name of whoever saved it, unless their account was deleted.
    pub author: Option<String>,
    /// Unix time it was saved.
    pub created: i64,
    /// The node as it was.
    pub node: Node,
}

/// Loads and saves content.
pub struct Content {
    pub(crate) db: PgPool,
    pub field_types: PluginRegistry<dyn FieldType>,
    pub presave: Dispatcher<NodePresave>,
}

impl Content {
    pub fn new(db: PgPool) -> Result<Self> {
        Ok(Self {
            db,
            field_types: field_types::built_in()?,
            presave: Dispatcher::default(),
        })
    }

    pub async fn types(&self) -> Result<Vec<ContentType>> {
        let types = sqlx::query_scalar!(
            r#"SELECT data AS "data: Json<ContentType>" FROM config
            WHERE starts_with(name, $1) ORDER BY name"#,
            TYPE_PREFIX
        )
        .fetch_all(&self.db)
        .await?;
        Ok(types
            .into_iter()
            .map(|Json(content_type)| content_type)
            .collect())
    }

    pub async fn content_type(&self, id: &str) -> Result<ContentType> {
        sqlx::query_scalar!(
            r#"SELECT data AS "data: Json<ContentType>" FROM config WHERE name = $1"#,
            format!("{TYPE_PREFIX}{id}")
        )
        .fetch_optional(&self.db)
        .await?
        .map(|Json(content_type)| content_type)
        .ok_or_else(|| Error::UnknownType(id.to_owned()))
    }

    pub async fn create_type(&self, content_type: &ContentType) -> Result<()> {
        self.validate_type(content_type).await?;
        let result = sqlx::query!(
            "INSERT INTO config (name, data) VALUES ($1, $2) ON CONFLICT DO NOTHING",
            format!("{TYPE_PREFIX}{}", content_type.id),
            Json(content_type) as _
        )
        .execute(&self.db)
        .await?;
        if result.rows_affected() == 0 {
            return Err(Error::invalid(
                "id",
                "Another content type already has this ID.",
            ));
        }
        Ok(())
    }

    /// Changes a content type. `original` is the version that was edited.
    pub async fn update_type(&self, original: &ContentType, changed: &ContentType) -> Result<()> {
        self.validate_type(changed).await?;
        original.validate_change(changed)?;
        let name = format!("{TYPE_PREFIX}{}", original.id);

        let mut tx = self.db.begin().await?;
        let Json(current) = sqlx::query_scalar!(
            r#"SELECT data AS "data: Json<ContentType>" FROM config WHERE name = $1 FOR UPDATE"#,
            name
        )
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| Error::UnknownType(original.id.clone()))?;
        if current != *original {
            return Err(Error::Conflict);
        }
        sqlx::query!(
            "UPDATE config SET data = $2 WHERE name = $1",
            name,
            Json(changed) as _
        )
        .execute(&mut *tx)
        .await?;
        index_terms(&mut tx, changed, None).await?;
        invalidate(&mut tx, &[changed.cache_tag(), NODE_LIST_TAG.to_owned()]).await?;
        tx.commit().await?;
        Ok(())
    }

    async fn validate_type(&self, content_type: &ContentType) -> Result<()> {
        content_type.validate(&self.field_types)?;
        let vocabularies = self.vocabularies().await?;
        let exists = |id: &str| vocabularies.iter().any(|vocabulary| vocabulary.id == id);
        for (index, field) in content_type.fields.iter().enumerate() {
            if field.field_type == field_types::TERM && !field.term_vocabulary().is_some_and(exists)
            {
                let field = format!("fields.{index}.vocabulary");
                return Err(Error::invalid(&field, "Choose a vocabulary."));
            }
        }
        Ok(())
    }

    /// Drops values that no longer fit the content type, such as those of
    /// fields that were removed from it, and terms that were deleted. Returns
    /// the terms that are left.
    pub async fn fit(&self, content_type: &ContentType, fields: &mut Fields) -> Result<Vec<Term>> {
        fields.retain(|name, values| {
            let field = content_type.fields.iter().find(|field| field.name == *name);
            let Some(field_type) = field.and_then(|field| self.field_types.get(&field.field_type))
            else {
                return false;
            };
            values.retain(|value| field_type.validate(value).is_ok());
            true
        });
        let terms = self.referenced_terms(fields).await?;
        for field in &content_type.fields {
            if let (Some(vocabulary), Some(values)) =
                (field.term_vocabulary(), fields.get_mut(&field.name))
            {
                values.retain(|value| is_term(value, vocabulary, &terms));
            }
        }
        Ok(terms)
    }

    pub async fn load(&self, id: EntityId) -> Result<Option<Node>> {
        Ok(self.load_many(&[id.0]).await?.pop())
    }

    pub async fn load_by_alias(&self, alias: &str) -> Result<Option<Node>> {
        let id = sqlx::query_scalar!("SELECT entity_id FROM path_alias WHERE alias = $1", alias)
            .fetch_optional(&self.db)
            .await?;
        match id {
            Some(id) => self.load(EntityId(id)).await,
            None => Ok(None),
        }
    }

    /// The newest nodes, newest first.
    pub async fn recent(&self, published_only: bool, limit: i64) -> Result<Vec<Node>> {
        let ids = sqlx::query_scalar!(
            "SELECT entity.id FROM entity
            JOIN revision_translation ON revision_id = current_revision AND langcode = $1
            WHERE entity_type = 'node' AND (published OR NOT $2)
            ORDER BY created_at DESC, entity.id DESC LIMIT $3",
            LANGCODE,
            published_only,
            limit
        )
        .fetch_all(&self.db)
        .await?;
        self.load_many(&ids).await
    }

    /// The newest published nodes that have the term.
    pub async fn tagged(&self, term: &Term, limit: i64) -> Result<Vec<Node>> {
        let ids = sqlx::query_scalar!(
            "SELECT entity.id FROM entity
            JOIN revision_translation ON revision_id = current_revision AND langcode = $1
            WHERE entity_type = 'node' AND published
                AND EXISTS (SELECT FROM entity_ref WHERE entity_id = entity.id AND target_id = $2)
            ORDER BY created_at DESC, entity.id DESC LIMIT $3",
            LANGCODE,
            term.id.0,
            limit
        )
        .fetch_all(&self.db)
        .await?;
        self.load_many(&ids).await
    }

    /// Loads nodes in the order given, skipping any that do not exist.
    async fn load_many(&self, ids: &[i64]) -> Result<Vec<Node>> {
        let rows = sqlx::query!(
            r#"SELECT entity.id, bundle, owner_id, current_revision, title, published,
                fields AS "fields: Json<Fields>",
                alias AS "alias?",
                extract(epoch FROM created_at)::bigint AS "created!"
            FROM entity
            JOIN revision_translation ON revision_id = current_revision AND langcode = $1
            LEFT JOIN path_alias ON entity_id = entity.id
            WHERE entity.id = ANY($2) AND entity_type = 'node'
            ORDER BY array_position($2, entity.id)"#,
            LANGCODE,
            ids
        )
        .fetch_all(&self.db)
        .await?;
        let nodes = rows.into_iter().map(|row| Node {
            id: Some(EntityId(row.id)),
            revision: row.current_revision,
            content_type: row.bundle,
            title: row.title,
            published: row.published,
            owner: row.owner_id.map(UserId),
            alias: row.alias,
            fields: row.fields.0,
            created: Some(row.created),
        });
        Ok(nodes.collect())
    }

    /// The node's latest versions, newest first.
    pub async fn history(&self, node: &Node) -> Result<Vec<Revision>> {
        self.revisions(node, None).await
    }

    pub async fn revision(&self, node: &Node, id: i64) -> Result<Option<Revision>> {
        Ok(self.revisions(node, Some(id)).await?.pop())
    }

    async fn revisions(&self, node: &Node, id: Option<i64>) -> Result<Vec<Revision>> {
        let rows = sqlx::query!(
            r#"SELECT revision.id, title, published, fields AS "fields: Json<Fields>",
                users.name AS "author?",
                extract(epoch FROM revision.created_at)::bigint AS "created!"
            FROM revision
            JOIN revision_translation ON revision_id = revision.id AND langcode = $1
            LEFT JOIN users ON users.id = author_id
            WHERE entity_id = $2 AND ($3::bigint IS NULL OR revision.id = $3)
            ORDER BY revision.id DESC LIMIT 100"#,
            LANGCODE,
            node.id.map(|id| id.0),
            id
        )
        .fetch_all(&self.db)
        .await?;
        let revisions = rows.into_iter().map(|row| Revision {
            id: row.id,
            author: row.author,
            created: row.created,
            node: Node {
                revision: Some(row.id),
                title: row.title,
                published: row.published,
                fields: row.fields.0,
                ..node.clone()
            },
        });
        Ok(revisions.collect())
    }

    /// Saves the node as a new revision and returns its ID.
    pub async fn save(&self, node: Node, author: Option<UserId>) -> Result<EntityId> {
        let mut event = NodePresave(node);
        self.presave.dispatch(&mut event).await?;
        let mut node = event.0;
        node.title = node.title.trim().to_owned();
        for values in node.fields.values_mut() {
            // Blank text does not count as a value.
            values.retain(|value| !value.is_blank());
        }
        let content_type = self.content_type(&node.content_type).await?;
        content_type.validate_node(&node, &self.field_types)?;
        let terms = self.referenced_terms(&node.fields).await?;
        for field in &content_type.fields {
            if let (Some(vocabulary), Some(values)) =
                (field.term_vocabulary(), node.fields.get(&field.name))
                && !values
                    .iter()
                    .all(|value| is_term(value, vocabulary, &terms))
            {
                let field = format!("fields.{}", field.name);
                return Err(Error::invalid(&field, "Choose a term from the list."));
            }
        }

        let mut tx = self.db.begin().await?;
        let id = match node.id {
            Some(EntityId(id)) => {
                let current = sqlx::query_scalar!(
                    "SELECT current_revision FROM entity
                    WHERE id = $1 AND entity_type = 'node' FOR UPDATE",
                    id
                )
                .fetch_optional(&mut *tx)
                .await?
                .ok_or(Error::NotFound)?;
                if current != node.revision {
                    return Err(Error::Conflict);
                }
                id
            }
            None => {
                sqlx::query_scalar!(
                    "INSERT INTO entity (entity_type, bundle, owner_id)
                    VALUES ('node', $1, $2) RETURNING id",
                    node.content_type,
                    node.owner.map(|owner| owner.0)
                )
                .fetch_one(&mut *tx)
                .await?
            }
        };
        let revision = sqlx::query_scalar!(
            "INSERT INTO revision (entity_id, author_id) VALUES ($1, $2) RETURNING id",
            id,
            author.map(|author| author.0)
        )
        .fetch_one(&mut *tx)
        .await?;
        sqlx::query!(
            "INSERT INTO revision_translation (revision_id, langcode, title, published, fields)
            VALUES ($1, $2, $3, $4, $5)",
            revision,
            LANGCODE,
            node.title,
            node.published,
            Json(&node.fields) as _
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

        sqlx::query!("DELETE FROM path_alias WHERE entity_id = $1", id)
            .execute(&mut *tx)
            .await?;
        if let Some(alias) = &node.alias {
            let added = sqlx::query!(
                "INSERT INTO path_alias (alias, entity_id) VALUES ($1, $2)
                ON CONFLICT (alias) DO NOTHING",
                alias,
                id
            )
            .execute(&mut *tx)
            .await?;
            if added.rows_affected() == 0 {
                return Err(Error::invalid(
                    "alias",
                    "Other content already uses this path.",
                ));
            }
        }

        index_terms(&mut tx, &content_type, Some(id)).await?;
        node.id = Some(EntityId(id));
        invalidate(&mut tx, &changed_tags(&node)).await?;
        tx.commit().await?;
        Ok(EntityId(id))
    }

    /// Deletes the node and all its revisions.
    pub async fn delete(&self, node: &Node) -> Result<()> {
        let Some(EntityId(id)) = node.id else {
            return Err(Error::NotFound);
        };
        let mut tx = self.db.begin().await?;
        sqlx::query!(
            "DELETE FROM entity WHERE id = $1 AND entity_type = 'node'",
            id
        )
        .execute(&mut *tx)
        .await?;
        invalidate(&mut tx, &changed_tags(node)).await?;
        tx.commit().await?;
        Ok(())
    }
}

fn is_term(value: &FieldValue, vocabulary: &str, terms: &[Term]) -> bool {
    terms
        .iter()
        .any(|term| *value == FieldValue::Ref(term.id) && term.vocabulary == vocabulary)
}

fn changed_tags(node: &Node) -> Vec<String> {
    node.cache_tag()
        .into_iter()
        .chain([NODE_LIST_TAG.to_owned()])
        .collect()
}
