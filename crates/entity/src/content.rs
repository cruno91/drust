use rustpal_auth::{Account, AccountPermissions, UserId};
use rustpal_cache::invalidate;
use rustpal_core::{
    ContentEvent, ContentEventKind, Dispatcher, Entity, EntityId, FieldType, FieldValue,
    PluginRegistry, ReservedPaths,
};
use sqlx::{PgConnection, PgPool, types::Json};

use crate::{
    ADMINISTER_REDIRECTS, ContentType, Error, FieldDefinition, NODE_LIST_TAG, Node, Operation,
    Result, State, TypeContext, WORKFLOW_PREFIX, WaitingDraft, Workflow, config,
    field_types::{self, CONTENT},
    node::Fields,
    redirect,
    references::{References, index_references},
    search::{SearchLanguage, enqueue_reindex, index_node},
    workflow::set_published,
};

/// Content is stored per language, but only this one can be edited so far.
pub const LANGCODE: &str = "en";

/// Versions on a page of the history.
pub const HISTORY_PAGE: i64 = 50;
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
    /// Paths of pages that modules add, which content cannot use as an alias.
    pub reserved_paths: ReservedPaths,
    pub presave: Dispatcher<NodePresave>,
}

impl Content {
    /// With the field types that come with the site. Modules add more with
    /// `with_field_types`; this is for tools and tests that do not use them.
    pub fn new(db: PgPool) -> Result<Self> {
        let mut field_types = PluginRegistry::default();
        for field_type in field_types::built_in() {
            field_types.register(field_type)?;
        }
        Ok(Self::with_field_types(db, field_types))
    }

    pub fn with_field_types(db: PgPool, field_types: PluginRegistry<dyn FieldType>) -> Self {
        Self {
            db,
            field_types,
            reserved_paths: ReservedPaths::default(),
            presave: Dispatcher::default(),
        }
    }

    /// Content cannot get an alias that one of these pages of the site has.
    #[must_use]
    pub fn with_reserved_paths(mut self, paths: ReservedPaths) -> Self {
        self.reserved_paths = paths;
        self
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
        let mut tags = vec![changed.cache_tag(), NODE_LIST_TAG.to_owned()];
        if original.workflow != changed.workflow {
            tags.extend(self.change_workflow(&mut tx, changed).await?);
        }
        // Fields and states decide what is searchable. A new label does not.
        if original.fields != changed.fields || original.workflow != changed.workflow {
            enqueue_reindex(&mut tx).await?;
        }
        config::update(
            &mut tx,
            &format!("{TYPE_PREFIX}{}", original.id),
            original,
            changed,
        )
        .await?;
        index_references(&mut tx, changed, None).await?;
        invalidate(&mut tx, &tags).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Moves the content of a type to another workflow, or to none. Versions
    /// can only be in states that the new workflow has. Returns the cache tags
    /// of the content that is published or not as a result.
    async fn change_workflow(
        &self,
        tx: &mut PgConnection,
        content_type: &ContentType,
    ) -> Result<Vec<String>> {
        let (known, published): (Vec<String>, Vec<String>) = match &content_type.workflow {
            Some(id) => {
                let workflow = self
                    .workflow(id)
                    .await?
                    .ok_or_else(|| Error::invalid("workflow", "This workflow does not exist."))?;
                let ids = |published_only: bool| {
                    workflow
                        .states
                        .iter()
                        .filter(|state| state.published || !published_only)
                        .map(|state| state.id.clone())
                        .collect()
                };
                (ids(false), ids(true))
            }
            None => (
                vec!["draft".into(), "published".into()],
                vec!["published".into()],
            ),
        };
        let used = sqlx::query_scalar!(
            r#"SELECT DISTINCT state FROM revision_translation
            JOIN revision ON revision.id = revision_id
            JOIN entity ON entity.id = entity_id
            WHERE entity_type = 'node' AND bundle = $1 AND NOT state = ANY($2)
            ORDER BY state"#,
            content_type.id,
            &known
        )
        .fetch_all(&mut *tx)
        .await?;
        if !used.is_empty() {
            return Err(Error::invalid(
                "workflow",
                format!(
                    "Versions of this content are in states that this choice does not have: {}. Change them first.",
                    used.join(", ")
                ),
            ));
        }
        set_published(tx, std::slice::from_ref(&content_type.id), &published).await
    }

    /// Checks the content type in the transaction that saves it, which keeps
    /// the image styles it uses from being deleted in between.
    async fn validate_type(&self, tx: &mut PgConnection, content_type: &ContentType) -> Result<()> {
        let image_styles = config::names_locked(tx, config::IMAGE_STYLE_PREFIX).await?;
        let workflows = config::names_locked(tx, WORKFLOW_PREFIX).await?;
        // Locked, so that a vocabulary that a field uses is not deleted
        // before the type is saved; the list is read after the lock.
        config::names_locked(tx, crate::taxonomy::VOCABULARY_PREFIX).await?;
        let types = self.types().await?;
        content_type.check(&TypeContext {
            field_types: &self.field_types,
            vocabularies: &self.vocabularies().await?,
            types: &types,
            image_styles: &image_styles,
            workflows: &workflows,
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

    /// Nodes whose newest version is in the state, longest first.
    pub async fn in_state(&self, state: &State, limit: i64) -> Result<Vec<Node>> {
        let ids = sqlx::query_scalar!(
            "SELECT entity.id FROM entity
            JOIN revision_translation ON revision_id = latest_revision AND langcode = $1
            WHERE entity_type = 'node' AND state = $3
            ORDER BY latest_revision LIMIT $2",
            LANGCODE,
            limit,
            state.as_str()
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
                live.state AS "state: State", live.published, live.fields AS "fields: Json<Fields>",
                path_alias.alias AS "alias?",
                extract(epoch FROM created_at)::bigint AS "created!",
                latest_revision, latest.state AS "latest_state?: State",
                latest.published AS "latest_published?"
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
            published: row.published,
            draft: match (row.latest_revision, row.latest_state, row.latest_published) {
                (Some(revision), Some(state), Some(published)) => Some(WaitingDraft {
                    revision,
                    state,
                    published,
                }),
                _ => None,
            },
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
            Some(WaitingDraft { revision, .. }) => {
                let revision = self.revision(&node, revision).await?;
                Ok(revision.ok_or(Error::NotFound)?.node)
            }
            None => Ok(node),
        }
    }

    /// The node's latest versions, newest first.
    pub async fn history(&self, node: &Node) -> Result<Vec<Revision>> {
        self.revisions(node, None, (true, &[], 100, 0)).await
    }

    /// One page of the node's versions, newest first, and the number of pages.
    /// Versions that visitors cannot see are left out unless `unpublished`,
    /// or the version is in one of `states`: who may see them is the same for
    /// all versions of a node, so this can be decided in the query.
    pub async fn history_page(
        &self,
        node: &Node,
        page: i64,
        unpublished: bool,
        states: &[String],
    ) -> Result<(Vec<Revision>, i64, i64)> {
        let total = sqlx::query_scalar!(
            r#"SELECT count(*) AS "count!" FROM revision
            JOIN revision_translation ON revision_id = revision.id AND langcode = $1
            WHERE entity_id = $2 AND (published OR $3 OR state = ANY($4))"#,
            LANGCODE,
            node.id.map(|id| id.0),
            unpublished,
            states
        )
        .fetch_one(&self.db)
        .await?;
        let pages = ((total + HISTORY_PAGE - 1) / HISTORY_PAGE).max(1);
        let page = page.clamp(1, pages);
        let revisions = self
            .revisions(
                node,
                None,
                (unpublished, states, HISTORY_PAGE, (page - 1) * HISTORY_PAGE),
            )
            .await?;
        Ok((revisions, page, pages))
    }

    pub async fn revision(&self, node: &Node, id: i64) -> Result<Option<Revision>> {
        Ok(self
            .revisions(node, Some(id), (true, &[], 1, 0))
            .await?
            .pop())
    }

    /// `window` is whether to include versions that visitors cannot see, the
    /// states that are seen anyway, the limit and the offset.
    async fn revisions(
        &self,
        node: &Node,
        id: Option<i64>,
        window: (bool, &[String], i64, i64),
    ) -> Result<Vec<Revision>> {
        let rows = sqlx::query!(
            r#"SELECT revision.id, title, state AS "state: State", published, alias, note,
                revision_translation.fields AS "fields: Json<Fields>",
                users.name AS "author?",
                extract(epoch FROM revision.created_at)::bigint AS "created!"
            FROM revision
            JOIN revision_translation ON revision_id = revision.id AND langcode = $1
            LEFT JOIN users ON users.id = author_id
            WHERE entity_id = $2 AND ($3::bigint IS NULL OR revision.id = $3)
                AND (published OR $4 OR state = ANY($5))
            ORDER BY revision.id DESC LIMIT $6 OFFSET $7"#,
            LANGCODE,
            node.id.map(|id| id.0),
            id,
            window.0,
            window.1,
            window.2,
            window.3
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
                published: row.published,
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
        let node = if content_type.workflow.is_some() {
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

    /// Like `save_as`, for a change to the live version while a newer draft
    /// waits, such as taking the page offline. `node` is the live version. The
    /// draft keeps waiting. Only states that go live are possible.
    pub async fn save_live_as(
        &self,
        node: Node,
        account: &Account,
        permissions: &AccountPermissions,
        note: &str,
    ) -> Result<EntityId> {
        let content_type = self.content_type(&node.content_type).await?;
        let Some(workflow) = self.workflow_of(&content_type).await? else {
            return Err(Error::Denied);
        };
        let from = self.live_states(&node).await?;
        if !workflow
            .usable(&from, permissions)
            .any(|transition| transition.to == *node.state.as_str())
        {
            return Err(Error::Denied);
        }
        self.check_new_references(&content_type, &node, account, permissions, None)
            .await?;
        self.store(node, account.id(), note, true, Some(permissions))
            .await
    }

    /// Brings back the title and fields of an earlier version of `node`, as a
    /// new version. `node` is the version being edited. The revision is loaded
    /// here and must belong to that node, so a caller cannot restore the
    /// content of another one: that is `NotFound`, as for a missing revision.
    /// References in the earlier version count as already there. Moderated
    /// content starts again from the first state of its workflow.
    pub async fn restore_as(
        &self,
        node: Node,
        revision_id: i64,
        account: &Account,
        permissions: &AccountPermissions,
    ) -> Result<EntityId> {
        if !node
            .access(Operation::Restore, account, permissions)
            .is_allowed()
        {
            return Err(Error::Denied);
        }
        let (node, kept) = self.restored(node, revision_id).await?;
        self.save_as_keeping(node, account, permissions, "", Some(&kept))
            .await
    }

    /// `node` with the title and fields of one of its earlier versions, as
    /// restoring would save it, and the raw fields of that version, which
    /// count as kept. Moderated content starts from its first state again.
    /// The revision must be one of this node: otherwise `NotFound`.
    pub async fn restored(&self, mut node: Node, revision_id: i64) -> Result<(Node, Fields)> {
        let revision = self
            .revision(&node, revision_id)
            .await?
            .ok_or(Error::NotFound)?;
        let content_type = self.content_type(&node.content_type).await?;
        if let Some(workflow) = self.workflow_of(&content_type).await? {
            node.state = workflow.initial_state();
        }
        node.title = revision.node.title;
        node.fields = revision.node.fields.clone();
        self.fit(&content_type, &mut node.fields).await?;
        Ok((node, revision.node.fields))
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
        if let Some(workflow) = self.workflow_of(&content_type).await? {
            let from = self.states_to_leave(&node, &workflow).await?;
            if !workflow
                .usable(&from, permissions)
                .any(|transition| transition.to == *node.state.as_str())
            {
                return Err(Error::Denied);
            }
        }
        self.check_new_references(&content_type, &node, account, permissions, kept)
            .await?;
        self.store(node, account.id(), note, false, Some(permissions))
            .await
    }

    /// The state that a node is changed from: that of the version being
    /// edited, which is the newest one, or the first state for new content.
    pub async fn states_to_leave(&self, node: &Node, workflow: &Workflow) -> Result<Vec<State>> {
        let Some(EntityId(id)) = node.id else {
            return Ok(vec![workflow.initial_state()]);
        };
        let states = sqlx::query_scalar!(
            r#"SELECT state AS "state: State" FROM revision_translation
            JOIN entity ON revision_id = latest_revision
            WHERE entity.id = $1 AND langcode = $2"#,
            id,
            LANGCODE
        )
        .fetch_all(&self.db)
        .await?;
        Ok(states)
    }

    /// The state of the live version, which is what actions on the live page
    /// start from.
    pub async fn live_states(&self, node: &Node) -> Result<Vec<State>> {
        let Some(EntityId(id)) = node.id else {
            return Ok(vec![]);
        };
        let states = sqlx::query_scalar!(
            r#"SELECT state AS "state: State" FROM revision_translation
            JOIN entity ON revision_id = current_revision
            WHERE entity.id = $1 AND langcode = $2"#,
            id,
            LANGCODE
        )
        .fetch_all(&self.db)
        .await?;
        Ok(states)
    }

    /// Refuses references to content that the account cannot view, unless the
    /// version being edited already had them: someone else may have added those.
    /// Content that does not exist gets the same answer, so that saving cannot
    /// be used to find out which content exists.
    pub(crate) async fn check_new_references(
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
                        let expected = if content_type.workflow.is_some() {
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
        self.store(node, author, note, false, None).await
    }

    /// Saves the node. With `on_live`, it is a new live version made from the
    /// live one, and a newer draft that waits keeps waiting.
    async fn store(
        &self,
        node: Node,
        author: Option<UserId>,
        note: &str,
        on_live: bool,
        permissions: Option<&AccountPermissions>,
    ) -> Result<EntityId> {
        self.store_from(node, author, note, on_live, permissions, None)
            .await
    }

    /// Like `store`. With `scheduled`, the save is that scheduled change: the
    /// transition starts from the states of the version that was approved
    /// instead of the version that is being replaced, and the change is marked done in the same transaction, so that a
    /// crash can never make it run twice. If it is no longer waiting, this is
    /// a conflict and nothing is saved.
    pub(crate) async fn store_from(
        &self,
        node: Node,
        author: Option<UserId>,
        note: &str,
        on_live: bool,
        permissions: Option<&AccountPermissions>,
        scheduled: Option<Scheduled<'_>>,
    ) -> Result<EntityId> {
        let start = scheduled.as_ref().and_then(|found| found.start);
        let schedule = scheduled.as_ref().map(|found| found.id);
        let mut event = NodePresave(node);
        self.presave.dispatch(&mut event).await?;
        let mut node = event.0;
        node.title = node.title.trim().to_owned();
        for values in node.fields.values_mut() {
            // Blank text does not count as a value.
            values.retain(|value| !value.is_blank());
        }
        let content_type = self.content_type(&node.content_type).await?;
        content_type.validate_node(&node, &self.field_types, &self.reserved_paths)?;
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

        let mut tx = self.db.begin().await?;
        // Locked, so that the content type cannot be deleted before this is
        // saved: deleting waits for the lock, then counts the content.
        sqlx::query_scalar!(
            "SELECT name FROM config WHERE name = $1 FOR SHARE",
            format!("{TYPE_PREFIX}{}", content_type.id)
        )
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| Error::UnknownType(content_type.id.clone()))?;
        // Locked, so that the workflow cannot change before this is saved.
        let workflow = match &content_type.workflow {
            Some(id) => Some(
                config::get_locked::<Workflow>(&mut tx, &format!("{WORKFLOW_PREFIX}{id}"))
                    .await?
                    .ok_or_else(|| Error::invalid("workflow", "This workflow does not exist."))?,
            ),
            None => None,
        };
        // Whether visitors see this version, and whether it replaces the live
        // one. Without a workflow, content is a draft or published.
        let (published, live) = match &workflow {
            Some(workflow) => match workflow.state(node.state.as_str()) {
                Some(state) => (state.published, state.live),
                None => {
                    return Err(Error::invalid(
                        "state",
                        "The workflow of this content type does not have this state.",
                    ));
                }
            },
            None if node.state == State::draft() => (false, true),
            None if node.state == State::published() => (true, true),
            None => {
                return Err(Error::invalid(
                    "state",
                    "This content type is not moderated.",
                ));
            }
        };

        let mut is_published = false;
        let is_new = node.id.is_none();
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
                // After the entity row, which deleting the node locks first.
                if let Some(schedule) = schedule {
                    let marked = sqlx::query!(
                        "UPDATE scheduled_transition SET state = 'done', finished_at = now()
                        WHERE id = $1 AND state = 'waiting'",
                        schedule
                    )
                    .execute(&mut *tx)
                    .await?;
                    if marked.rows_affected() != 1 {
                        return Err(Error::Conflict);
                    }
                }
                // Without a workflow, a draft that was waiting no longer counts.
                let expected = if workflow.is_some() && !on_live {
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
                if let Some(workflow) = &workflow {
                    // The transition starts from the version being changed.
                    let from = sqlx::query_scalar!(
                        r#"SELECT state AS "state: State" FROM revision_translation
                        WHERE revision_id = $1 AND langcode = $2"#,
                        expected,
                        LANGCODE
                    )
                    .fetch_all(&mut *tx)
                    .await?;
                    let from = start.unwrap_or(&from);
                    check_transition(workflow, from, &node.state, permissions)?;
                    if on_live && !live {
                        return Err(Error::invalid(
                            "state",
                            "Only a state that goes live can replace the live page.",
                        ));
                    }
                }
                id
            }
            None => {
                if let Some(workflow) = &workflow {
                    check_transition(
                        workflow,
                        &[workflow.initial_state()],
                        &node.state,
                        permissions,
                    )?;
                }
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
            "INSERT INTO revision (entity_id, author_id, note) VALUES ($1, $2, $3) RETURNING id",
            id,
            author.map(|author| author.0),
            note.trim()
        )
        .fetch_one(&mut *tx)
        .await?;
        sqlx::query!(
            "INSERT INTO revision_translation (revision_id, langcode, title, state, published, alias, fields)
            VALUES ($1, $2, $3, $4, $5, $6, $7)",
            revision,
            LANGCODE,
            node.title,
            &node.state as &State,
            published,
            node.alias,
            Json(&node.fields) as _
        )
        .execute(&mut *tx)
        .await?;
        // Published content stays as it is while a draft waits beside it.
        let waits = workflow.is_some() && is_published && !live;
        sqlx::query!(
            "UPDATE entity SET
                latest_revision = CASE WHEN $4 AND latest_revision <> current_revision
                    THEN latest_revision ELSE $2 END,
                current_revision = CASE WHEN $3 THEN current_revision ELSE $2 END
            WHERE id = $1",
            id,
            revision,
            waits,
            on_live
        )
        .execute(&mut *tx)
        .await?;
        let may_replace = permissions.is_some_and(|rules| rules.has(&ADMINISTER_REDIRECTS));
        // A draft that waits only checks: the path is not the content's yet, so
        // the redirect stays until the version with the path goes live.
        redirect::claim(
            &mut tx,
            node.alias.as_deref(),
            id,
            may_replace,
            !waits,
            author,
        )
        .await?;
        if waits {
            check_alias(&mut tx, node.alias.as_deref(), id).await?;
        } else {
            set_alias(&mut tx, node.alias.as_deref(), id).await?;
            index_references(&mut tx, &content_type, Some(id)).await?;
            let language = SearchLanguage::current(&mut tx).await?;
            index_node(&mut tx, &self.field_types, &content_type, id, language).await?;
        }

        node.id = Some(EntityId(id));
        invalidate(&mut tx, &changed_tags(&node)).await?;
        let kind = match (is_new, is_published, published) {
            (true, _, _) => ContentEventKind::Created,
            _ if waits => ContentEventKind::Updated,
            (_, false, true) => ContentEventKind::Published,
            (_, true, false) => ContentEventKind::Unpublished,
            _ => ContentEventKind::Updated,
        };
        let uuid = sqlx::query_scalar!(
            r#"SELECT uuid::text AS "uuid!" FROM entity WHERE id = $1"#,
            id
        )
        .fetch_one(&mut *tx)
        .await?;
        let event = ContentEvent::now(
            kind,
            EntityId(id),
            uuid,
            node.content_type.clone(),
            Some(revision),
            !waits,
            author.map(|author| author.0),
        );
        emit(&mut tx, &event).await?;
        tx.commit().await?;
        Ok(EntityId(id))
    }

    /// Deletes the node and all its revisions.
    pub async fn delete(&self, node: &Node) -> Result<()> {
        self.delete_as(node, None).await
    }

    /// Deletes the node, for the event that tells who did it.
    pub async fn delete_as(&self, node: &Node, actor: Option<UserId>) -> Result<()> {
        let Some(EntityId(id)) = node.id else {
            return Err(Error::NotFound);
        };
        let mut tx = self.db.begin().await?;
        let uuid = sqlx::query_scalar!(
            "DELETE FROM entity WHERE id = $1 AND entity_type = 'node' RETURNING uuid::text",
            id
        )
        .fetch_optional(&mut *tx)
        .await?
        .flatten();
        invalidate(&mut tx, &changed_tags(node)).await?;
        // Without a row there was nothing to delete, so nothing happened.
        if let Some(uuid) = uuid {
            let event = ContentEvent::now(
                ContentEventKind::Deleted,
                EntityId(id),
                uuid,
                node.content_type.clone(),
                None,
                true,
                actor.map(|actor| actor.0),
            );
            emit(&mut tx, &event).await?;
        }
        tx.commit().await?;
        Ok(())
    }
}

/// Queues the event in the transaction of the change. Modules read it from
/// the job queue once the change is saved.
pub(crate) async fn emit(tx: &mut PgConnection, event: &ContentEvent) -> Result<()> {
    rustpal_system::enqueue(tx, CONTENT_EVENT_JOB, event, None)
        .await
        .map_err(|error| match error {
            rustpal_system::Error::Database(error) => Error::Database(error),
            rustpal_system::Error::Json(error) => Error::Core(error.into()),
            rustpal_system::Error::Core(error) => Error::Core(error),
        })?;
    Ok(())
}

/// The kind of job that carries a [`ContentEvent`].
pub const CONTENT_EVENT_JOB: &str = "content.event";

/// Fails unless a transition leads from one of the states to the new one.
/// When someone is saving, they also need the permission for one, which is
/// checked here against the workflow that is locked for the save.
fn check_transition(
    workflow: &Workflow,
    from: &[State],
    to: &State,
    permissions: Option<&AccountPermissions>,
) -> Result<()> {
    if workflow.leading_to(from, to).next().is_none() {
        return Err(Error::invalid(
            "state",
            "The workflow does not allow this change from where the content is now.",
        ));
    }
    if let Some(permissions) = permissions
        && !workflow
            .usable(from, permissions)
            .any(|transition| transition.to == *to.as_str())
    {
        return Err(Error::Denied);
    }
    Ok(())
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

pub(crate) async fn set_alias(db: &mut PgConnection, alias: Option<&str>, node: i64) -> Result<()> {
    check_alias(db, alias, node).await?;
    let old = sqlx::query_scalar!("SELECT alias FROM path_alias WHERE entity_id = $1", node)
        .fetch_optional(&mut *db)
        .await?;
    sqlx::query!("DELETE FROM path_alias WHERE entity_id = $1", node)
        .execute(&mut *db)
        .await?;
    redirect::path_changed(db, node, old.as_deref(), alias).await?;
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

pub(crate) fn changed_tags(node: &Node) -> Vec<String> {
    node.cache_tag()
        .into_iter()
        .chain([NODE_LIST_TAG.to_owned()])
        .collect()
}

/// A scheduled change that a save carries out.
pub(crate) struct Scheduled<'a> {
    pub id: i64,
    /// The states the transition starts from, when a workflow decides it.
    pub start: Option<&'a [State]>,
}
