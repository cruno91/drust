use rustpal_auth::{Account, AccountPermissions, UserId};
use rustpal_cache::invalidate;
use rustpal_core::{Dispatcher, Entity, EntityId, FieldType, FieldValue, PluginRegistry};
use sqlx::{PgConnection, PgPool, types::Json};

use crate::{
    ContentType, Error, FieldDefinition, NODE_LIST_TAG, Node, Operation, Result, State,
    TypeContext, WaitingDraft, config,
    field_types::{self, CONTENT},
    node::Fields,
    references::{References, index_references},
};

/// Content is stored per language, but only this one can be edited so far.
pub const LANGCODE: &str = "en";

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
    /// Why it was saved. Not for visitors.
    pub note: String,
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
        config::list(&self.db, TYPE_PREFIX).await
    }

    pub async fn content_type(&self, id: &str) -> Result<ContentType> {
        config::get(&self.db, &format!("{TYPE_PREFIX}{id}"))
            .await?
            .ok_or_else(|| Error::UnknownType(id.to_owned()))
    }

    pub async fn create_type(&self, content_type: &ContentType) -> Result<()> {
        let mut tx = self.db.begin().await?;
        self.validate_type(&mut tx, content_type).await?;
        config::create(
            &mut tx,
            &format!("{TYPE_PREFIX}{}", content_type.id),
            content_type,
        )
        .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Changes a content type. `original` is the version that was edited.
    pub async fn update_type(&self, original: &ContentType, changed: &ContentType) -> Result<()> {
        let mut tx = self.db.begin().await?;
        self.validate_type(&mut tx, changed).await?;
        original.check_change(changed)?;
        config::update(
            &mut tx,
            &format!("{TYPE_PREFIX}{}", original.id),
            original,
            changed,
        )
        .await?;
        index_references(&mut tx, changed, None).await?;
        invalidate(&mut tx, &[changed.cache_tag(), NODE_LIST_TAG.to_owned()]).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Checks the content type in the transaction that saves it, which keeps
    /// the image styles it uses from being deleted in between.
    async fn validate_type(&self, tx: &mut PgConnection, content_type: &ContentType) -> Result<()> {
        let image_styles = config::names_locked(tx, config::IMAGE_STYLE_PREFIX).await?;
        let types = self.types().await?;
        content_type.check(&TypeContext {
            field_types: &self.field_types,
            vocabularies: &self.vocabularies().await?,
            types: &types,
            image_styles: &image_styles,
        })
    }

    /// Drops values that no longer fit the content type, such as those of
    /// fields that were removed from it, and references to things that were
    /// deleted. Returns what the remaining values refer to.
    pub async fn fit(&self, content_type: &ContentType, fields: &mut Fields) -> Result<References> {
        fields.retain(|name, values| {
            let field = content_type.fields.iter().find(|field| field.name == *name);
            let Some(field_type) = field.and_then(|field| self.field_types.get(&field.field_type))
            else {
                return false;
            };
            values.retain(|value| field_type.validate(value).is_ok());
            true
        });
        let references = self.references(fields).await?;
        for field in &content_type.fields {
            if let Some(values) = fields.get_mut(&field.name) {
                values.retain(|value| references.allow(field, value));
            }
        }
        Ok(references)
    }

    pub async fn load(&self, id: EntityId) -> Result<Option<Node>> {
        Ok(self.load_many(&[id.0]).await?.pop())
    }

    pub async fn load_by_alias(&self, alias: &str) -> Result<Option<Node>> {
        let id = sqlx::query_scalar!("SELECT entity_id FROM path_alias WHERE alias = $1", alias)
            .fetch_optional(&self.db)
            .await?;
        match id.flatten() {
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

    /// Nodes whose newest version waits for someone to check it, longest first.
    pub async fn in_review(&self, limit: i64) -> Result<Vec<Node>> {
        let ids = sqlx::query_scalar!(
            "SELECT entity.id FROM entity
            JOIN revision_translation ON revision_id = latest_revision AND langcode = $1
            WHERE entity_type = 'node' AND state = 'review'
            ORDER BY latest_revision LIMIT $2",
            LANGCODE,
            limit
        )
        .fetch_all(&self.db)
        .await?;
        self.load_many(&ids).await
    }

    /// The newest nodes with the text in their title. `types` limits the
    /// content types; none means any.
    pub async fn search(&self, text: &str, types: &[String], limit: i64) -> Result<Vec<Node>> {
        let ids = sqlx::query_scalar!(
            "SELECT entity.id FROM entity
            JOIN revision_translation ON revision_id = current_revision AND langcode = $1
            WHERE entity_type = 'node' AND strpos(lower(title), lower($2)) > 0
                AND (cardinality($4::text[]) = 0 OR bundle = ANY($4))
            ORDER BY entity.id DESC LIMIT $3",
            LANGCODE,
            text.trim(),
            limit,
            types
        )
        .fetch_all(&self.db)
        .await?;
        self.load_many(&ids).await
    }

    /// Loads nodes in the order given, skipping any that do not exist.
    pub async fn load_many(&self, ids: &[i64]) -> Result<Vec<Node>> {
        let rows = sqlx::query!(
            r#"SELECT entity.id, bundle, owner_id, current_revision, live.title,
                live.state AS "state: State", live.fields AS "fields: Json<Fields>",
                path_alias.alias AS "alias?",
                extract(epoch FROM created_at)::bigint AS "created!",
                latest_revision, latest.state AS "latest_state?: State"
            FROM entity
            JOIN revision_translation AS live
                ON live.revision_id = current_revision AND live.langcode = $1
            LEFT JOIN revision_translation AS latest
                ON latest.revision_id = latest_revision AND latest.langcode = $1
                AND latest_revision <> current_revision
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
            state: row.state,
            draft: row
                .latest_revision
                .zip(row.latest_state)
                .map(|(revision, state)| WaitingDraft { revision, state }),
            owner: row.owner_id.map(UserId),
            alias: row.alias,
            fields: row.fields.0,
            created: Some(row.created),
        });
        Ok(nodes.collect())
    }

    /// The version to continue from: the waiting draft, or else the live one.
    pub async fn latest(&self, node: Node) -> Result<Node> {
        match node.draft {
            Some(draft) => {
                let revision = self.revision(&node, draft.revision).await?;
                Ok(revision.ok_or(Error::NotFound)?.node)
            }
            None => Ok(node),
        }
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
            r#"SELECT revision.id, title, state AS "state: State", alias, note,
                revision_translation.fields AS "fields: Json<Fields>",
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
            note: row.note,
            node: Node {
                revision: Some(row.id),
                title: row.title,
                state: row.state,
                alias: row.alias,
                fields: row.fields.0,
                ..node.clone()
            },
        });
        Ok(revisions.collect())
    }

    /// The content type of a node, and the version of it to continue from.
    pub async fn version_to_edit(&self, node: Node) -> Result<(ContentType, Node)> {
        let content_type = self.content_type(&node.content_type).await?;
        let node = if content_type.moderated {
            self.latest(node).await?
        } else {
            node
        };
        Ok((content_type, node))
    }

    /// Saves the node for someone, if they may give it the state it has. Their
    /// access to the content itself has to be checked before.
    pub async fn save_as(
        &self,
        node: Node,
        account: &Account,
        permissions: &AccountPermissions,
        note: &str,
    ) -> Result<EntityId> {
        self.save_as_keeping(node, account, permissions, note, None)
            .await
    }

    /// Like `save_as`, for bringing back an earlier version of the same node:
    /// the references in `kept` count as already there.
    pub async fn restore_as(
        &self,
        node: Node,
        account: &Account,
        permissions: &AccountPermissions,
        kept: &Fields,
    ) -> Result<EntityId> {
        self.save_as_keeping(node, account, permissions, "", Some(kept))
            .await
    }

    async fn save_as_keeping(
        &self,
        node: Node,
        account: &Account,
        permissions: &AccountPermissions,
        note: &str,
        kept: Option<&Fields>,
    ) -> Result<EntityId> {
        let content_type = self.content_type(&node.content_type).await?;
        if content_type.moderated && !node.state.access(permissions).is_allowed() {
            return Err(Error::Denied);
        }
        self.check_new_references(&content_type, &node, account, permissions, kept)
            .await?;
        self.save_with_note(node, account.id(), note).await
    }

    /// Refuses references to content that the account cannot view, unless the
    /// version being edited already had them: someone else may have added those.
    /// Content that does not exist gets the same answer, so that saving cannot
    /// be used to find out which content exists.
    async fn check_new_references(
        &self,
        content_type: &ContentType,
        node: &Node,
        account: &Account,
        permissions: &AccountPermissions,
        kept: Option<&Fields>,
    ) -> Result<()> {
        // The version that save_with_note expects, not one the editor names.
        let before = match node.id {
            Some(EntityId(id)) => {
                let stored = sqlx::query!(
                    "SELECT current_revision, latest_revision FROM entity
                    WHERE id = $1 AND entity_type = 'node'",
                    id
                )
                .fetch_optional(&self.db)
                .await?;
                match stored {
                    Some(stored) => {
                        let expected = if content_type.moderated {
                            stored.latest_revision
                        } else {
                            stored.current_revision
                        };
                        match expected {
                            Some(revision) => self.revision(node, revision).await?,
                            None => None,
                        }
                    }
                    None => None,
                }
            }
            None => None,
        };
        for field in content_type
            .fields
            .iter()
            .filter(|f| f.field_type == CONTENT)
        {
            let old: Vec<_> = before
                .iter()
                .map(|revision| &revision.node.fields)
                .chain(kept)
                .flat_map(|fields| fields.get(&field.name).into_iter().flatten())
                .collect();
            let new: Vec<_> = values_of(node, field)
                .filter_map(|value| match value {
                    FieldValue::Ref(id) if !old.contains(&value) => Some(id.0),
                    _ => None,
                })
                .collect();
            let found = self.load_many(&new).await?;
            let viewable = |id: &i64| {
                found.iter().any(|other| {
                    other.id == Some(EntityId(*id))
                        && other
                            .access(Operation::View, account, permissions)
                            .is_allowed()
                })
            };
            if !new.iter().all(viewable) {
                return Err(Error::invalid(
                    &format!("fields.{}", field.name),
                    "Choose content that you can view.",
                ));
            }
        }
        Ok(())
    }

    /// Saves the node as a new revision and returns its ID.
    pub async fn save(&self, node: Node, author: Option<UserId>) -> Result<EntityId> {
        self.save_with_note(node, author, "").await
    }

    /// Saves the node, with the reason for the history.
    pub async fn save_with_note(
        &self,
        node: Node,
        author: Option<UserId>,
        note: &str,
    ) -> Result<EntityId> {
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
        let references = self.references(&node.fields).await?;
        for field in &content_type.fields {
            let mut values = node.fields.get(&field.name).into_iter().flatten();
            if !values.all(|value| references.allow(field, value)) {
                let message = if values_of(&node, field).any(|v| references.is_wrong_type(field, v))
                {
                    let types = self.types().await?;
                    let labels: Vec<_> = types
                        .iter()
                        .filter(|kind| field.content_types.contains(&kind.id))
                        .map(|kind| kind.label.as_str())
                        .collect();
                    format!("Choose content of type {}.", labels.join(" or "))
                } else {
                    "This no longer exists. Choose another.".to_owned()
                };
                return Err(Error::invalid(&format!("fields.{}", field.name), &message));
            }
        }

        if !content_type.moderated && matches!(node.state, State::Review | State::Archived) {
            return Err(Error::invalid(
                "state",
                "This content type is not moderated.",
            ));
        }

        let mut tx = self.db.begin().await?;
        let mut is_published = false;
        let id = match node.id {
            Some(EntityId(id)) => {
                let saved = sqlx::query!(
                    "SELECT current_revision, latest_revision FROM entity
                    WHERE id = $1 AND entity_type = 'node' FOR UPDATE",
                    id
                )
                .fetch_optional(&mut *tx)
                .await?
                .ok_or(Error::NotFound)?;
                // Without moderation, a draft that was waiting no longer counts.
                let expected = if content_type.moderated {
                    saved.latest_revision
                } else {
                    saved.current_revision
                };
                if expected != node.revision {
                    return Err(Error::Conflict);
                }
                is_published = sqlx::query_scalar!(
                    r#"SELECT EXISTS (
                        SELECT FROM revision_translation
                        WHERE revision_id = $1 AND langcode = $2 AND published
                    ) AS "published!""#,
                    saved.current_revision,
                    LANGCODE
                )
                .fetch_one(&mut *tx)
                .await?;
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
        if node.state == State::Archived && !is_published {
            return Err(Error::invalid(
                "state",
                "Only published content can be archived.",
            ));
        }
        let revision = sqlx::query_scalar!(
            "INSERT INTO revision (entity_id, author_id, note) VALUES ($1, $2, $3) RETURNING id",
            id,
            author.map(|author| author.0),
            note.trim()
        )
        .fetch_one(&mut *tx)
        .await?;
        sqlx::query!(
            "INSERT INTO revision_translation (revision_id, langcode, title, state, alias, fields)
            VALUES ($1, $2, $3, $4, $5, $6)",
            revision,
            LANGCODE,
            node.title,
            node.state as State,
            node.alias,
            Json(&node.fields) as _
        )
        .execute(&mut *tx)
        .await?;
        // Published content stays as it is while a draft waits beside it.
        let waits = content_type.moderated
            && is_published
            && matches!(node.state, State::Draft | State::Review);
        sqlx::query!(
            "UPDATE entity SET latest_revision = $2,
                current_revision = CASE WHEN $3 THEN current_revision ELSE $2 END
            WHERE id = $1",
            id,
            revision,
            waits
        )
        .execute(&mut *tx)
        .await?;
        if waits {
            check_alias(&mut tx, node.alias.as_deref(), id).await?;
        } else {
            set_alias(&mut tx, node.alias.as_deref(), id).await?;
            index_references(&mut tx, &content_type, Some(id)).await?;
        }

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

/// Fails if something else has the path.
async fn check_alias(db: &mut PgConnection, alias: Option<&str>, node: i64) -> Result<()> {
    let taken = sqlx::query_scalar!(
        r#"SELECT EXISTS (
            SELECT FROM path_alias WHERE alias = $1 AND entity_id IS DISTINCT FROM $2
        ) AS "taken!""#,
        alias,
        node
    )
    .fetch_one(db)
    .await?;
    if taken {
        return Err(Error::invalid(
            "alias",
            "Other content already uses this path.",
        ));
    }
    Ok(())
}

async fn set_alias(db: &mut PgConnection, alias: Option<&str>, node: i64) -> Result<()> {
    check_alias(db, alias, node).await?;
    sqlx::query!("DELETE FROM path_alias WHERE entity_id = $1", node)
        .execute(&mut *db)
        .await?;
    if let Some(alias) = alias {
        let added = sqlx::query!(
            "INSERT INTO path_alias (alias, entity_id) VALUES ($1, $2)
            ON CONFLICT (alias) DO NOTHING",
            alias,
            node
        )
        .execute(db)
        .await?;
        if added.rows_affected() == 0 {
            return Err(Error::invalid(
                "alias",
                "Other content already uses this path.",
            ));
        }
    }
    Ok(())
}

fn values_of<'a>(node: &'a Node, field: &FieldDefinition) -> impl Iterator<Item = &'a FieldValue> {
    node.fields.get(&field.name).into_iter().flatten()
}

fn changed_tags(node: &Node) -> Vec<String> {
    node.cache_tag()
        .into_iter()
        .chain([NODE_LIST_TAG.to_owned()])
        .collect()
}
