use std::{collections::BTreeMap, sync::Arc};

use axum::{
    Extension, Json,
    extract::{Path, Query, State},
    http::{HeaderValue, Method, StatusCode, Uri, header},
    response::{IntoResponse, Redirect, Response},
};
use rustpal_core::{Access, CacheMetadata, Entity, EntityId, FieldValue, Renderable};
use rustpal_entity::{
    ACCESS_CONTENT, ContentType, Error as EntityError, Fields, Head, NODE_LIST_TAG, Node,
    Operation, References, Resolved, Revision, State as ContentState, Term, Workflow, image_of,
    referenced_ids,
};
use rustpal_layout::LinkTarget;
use rustpal_media::{ImageStyle, Media};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{App, Error, Result, media, views, visitor::Visitor};

pub(crate) fn summary(node: &Node) -> Value {
    json!({
        "id": node.id,
        "title": node.title,
        "url": node.url(),
        "type": node.content_type,
        "state": node.state,
        "published": node.published,
        "created": node.created,
    })
}

struct Home {
    nodes: Vec<Node>,
    access: Access,
}

impl Renderable for Home {
    fn component(&self) -> &str {
        "Home"
    }
    fn props(&self) -> rustpal_core::Result<Value> {
        Ok(json!({ "nodes": self.nodes.iter().map(summary).collect::<Vec<_>>() }))
    }
    fn cache_metadata(&self) -> CacheMetadata {
        self.access.cache.clone().with_tag(NODE_LIST_TAG)
    }
}

pub(crate) async fn home(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    uri: Uri,
) -> Result<Response> {
    // What was chosen can be gone or closed by now. Then the newest content is
    // shown instead.
    match &visitor.site.front_page {
        Some(LinkTarget::Node(id)) => {
            if let Some(node) = app.content.load(*id).await?
                && can_view(&visitor, &node)
            {
                return show_node(&app, &visitor, node).await;
            }
        }
        Some(LinkTarget::View(id)) => match app.views.get(id).await {
            Ok(view) if view.access(&visitor.permissions).is_allowed() => {
                return views::show(&app, &visitor, view, &uri).await;
            }
            Ok(_) | Err(EntityError::NotFound) => {}
            Err(error) => return Err(error.into()),
        },
        _ => {}
    }
    let access = visitor.permissions.check(&ACCESS_CONTENT);
    if !access.is_allowed() {
        return Err(Error::Denied);
    }
    visitor.show(&Home {
        nodes: app.content.recent(true, 20).await?,
        access,
    })
}

struct NodePage {
    node: Node,
    /// What the page depends on besides the node itself.
    shown: CacheMetadata,
    fields: Vec<Value>,
    view: Access,
    update: Access,
    delete: Access,
    history: Access,
    moderation: Value,
}

impl Renderable for NodePage {
    fn component(&self) -> &str {
        "Node"
    }
    fn props(&self) -> rustpal_core::Result<Value> {
        Ok(json!({
            "node": summary(&self.node),
            "fields": self.fields,
            "canEdit": self.update.is_allowed(),
            "canDelete": self.delete.is_allowed(),
            "canViewHistory": self.history.is_allowed(),
            "moderation": self.moderation,
        }))
    }
    fn cache_metadata(&self) -> CacheMetadata {
        let cache = [&self.view, &self.update, &self.delete, &self.history]
            .into_iter()
            .fold(CacheMetadata::default(), |cache, access| {
                cache.merge(access.cache.clone())
            });
        cache.merge(self.shown.clone())
    }
}

/// The node's values, ready to show, and what they depend on.
pub(crate) async fn field_props(
    app: &App,
    visitor: &Visitor,
    content_type: &ContentType,
    node: &mut Node,
) -> Result<(Vec<Value>, CacheMetadata)> {
    let References {
        terms,
        media,
        nodes,
    } = app.content.fit(content_type, &mut node.fields).await?;
    let media = app.media.by_ids(&media).await?;
    let node_ids: Vec<_> = nodes.iter().map(|(id, _)| id.0).collect();
    let referenced = app.content.load_many(&node_ids).await?;
    // Only content that the visitor may view is shown. The answer depends on
    // the visitor and on the content, so the page does too.
    let mut shown = CacheMetadata::default();
    let mut visible = Vec::new();
    for other in &referenced {
        let access = other.access(Operation::View, &visitor.account, &visitor.permissions);
        shown = shown.merge(access.cache.clone());
        shown.tags.extend(other.cache_tag());
        if access.is_allowed() {
            visible.push(other);
        }
    }
    let styles = app.media.styles().await?;
    let style_of = |field: &rustpal_entity::FieldDefinition| {
        let id = field.image_style.as_deref()?;
        styles.iter().find(|style| style.id == id)
    };
    let fields = content_type
        .fields
        .iter()
        .filter_map(|field| {
            let values = node
                .fields
                .get(&field.name)
                .filter(|values| !values.is_empty())?;
            let formatter = app.content.field_types.get(&field.field_type)?.formatter();
            let links: Vec<_> = values
                .iter()
                .filter_map(|value| terms.iter().find(|term| *value == FieldValue::Ref(term.id)))
                .map(|term| json!({ "name": term.name, "url": term.url() }))
                .collect();
            let files: Vec<_> = values
                .iter()
                .filter_map(|value| media.iter().find(|item| *value == FieldValue::Ref(item.id)))
                .map(|item| media::props_in(item, style_of(field)))
                .collect();
            let pages: Vec<_> = values
                .iter()
                .filter_map(|value| visible.iter().find(|other| Some(value) == other.id.map(FieldValue::Ref).as_ref()))
                .map(|other| json!({ "title": other.title, "url": other.url() }))
                .collect();
            // Pages get what is shown, never the IDs of content that may be hidden.
            let hide = field.field_type == "content";
            let values: Vec<_> = values
                .iter()
                .filter(|_| !hide)
                .map(|value| match value {
                    FieldValue::Text(key) if field.field_type == "list" => {
                        let label = field.options.iter().find(|option| option.key == *key);
                        json!({ "type": "text", "value": label.map_or(key, |option| &option.label) })
                    }
                    FieldValue::Html(html) => {
                        let image = |id| media.iter().find(|item| item.id == id)?.html();
                        json!({ "type": "html", "value": html.fill_images(image) })
                    }
                    value => json!(value),
                })
                .collect();
            Some(json!({
                "label": field.label,
                "formatter": formatter,
                "values": values,
                "terms": links,
                "media": files,
                "nodes": pages,
            }))
        })
        .collect();
    let used: Vec<_> = content_type
        .fields
        .iter()
        .filter_map(|field| field.image_style.as_deref())
        .collect();
    let tags = terms
        .iter()
        .map(Term::cache_tag)
        .chain(media.iter().map(Media::cache_tag))
        .chain(
            styles
                .iter()
                .filter(|style| used.contains(&style.id.as_str()))
                .map(ImageStyle::cache_tag),
        );
    shown.tags.extend(tags);
    Ok((fields, shown))
}

/// The ways to give a version another state, for buttons: what the visitor may
/// do from the states, one for each state it leads to. Changes that keep the
/// state are left out when `others_only` is set, because saving is how those
/// are done.
fn changes(
    visitor: &Visitor,
    workflow: &Workflow,
    from: &[ContentState],
    others_only: bool,
) -> Vec<Value> {
    let mut seen = Vec::new();
    let mut changes = Vec::new();
    for transition in workflow.usable(from, &visitor.permissions) {
        let to = ContentState::new(&transition.to);
        if (others_only && from.contains(&to)) || seen.contains(&to) {
            continue;
        }
        let published = workflow
            .state(&transition.to)
            .is_some_and(|state| state.published);
        changes.push(json!({ "state": to, "label": transition.label, "published": published }));
        seen.push(to);
    }
    changes
}

/// Whether the visitor can publish from this state.
fn publishes(workflow: &Workflow, from: &ContentState, visitor: &Visitor) -> bool {
    workflow
        .usable(std::slice::from_ref(from), &visitor.permissions)
        .any(|transition| {
            workflow
                .state(&transition.to)
                .is_some_and(|state| state.published)
        })
}

/// What to show about moderation with a version of a node.
async fn moderation_props(
    app: &App,
    visitor: &Visitor,
    workflow: &Workflow,
    node: &Node,
    can_edit: bool,
) -> Result<Value> {
    let mut changes = changes(visitor, workflow, std::slice::from_ref(&node.state), true);
    // Without the right to edit, only those who can publish from here use
    // their other transitions, and the rest can only change what visitors
    // see (see `change_state`).
    if !can_edit && !publishes(workflow, &node.state, visitor) {
        let goes_live = |change: &Value| {
            change["state"]
                .as_str()
                .and_then(|state| workflow.state(state))
                .is_some_and(|state| state.live)
        };
        changes.retain(goes_live);
    }
    // Notes are for the people who work on the content.
    let revision = match node.revision {
        Some(id) if can_edit || !changes.is_empty() => app.content.revision(node, id).await?,
        _ => None,
    };
    Ok(json!({
        "revision": node.revision,
        "state": node.state,
        "stateLabel": state_label(workflow, &node.state),
        "changes": changes,
        "note": revision.map(|revision| revision.note),
    }))
}

pub(crate) fn state_label(workflow: &Workflow, state: &ContentState) -> String {
    workflow
        .state(state.as_str())
        .map_or_else(|| state.to_string(), |state| state.label.clone())
}

async fn node_page(
    app: &App,
    visitor: &Visitor,
    content_type: &ContentType,
    mut node: Node,
) -> Result<NodePage> {
    let workflow = app.content.workflow_of(content_type).await?;
    let access = |operation| {
        node.access_in(
            operation,
            &visitor.account,
            &visitor.permissions,
            workflow.as_ref(),
        )
    };
    let [view, update, delete, history] = [
        Operation::View,
        Operation::Update,
        Operation::Delete,
        Operation::ViewHistory,
    ]
    .map(access);
    if !view.is_allowed() {
        return Err(Error::Denied);
    }
    let moderation = match workflow {
        Some(workflow) => {
            moderation_props(app, visitor, &workflow, &node, update.is_allowed()).await?
        }
        None => Value::Null,
    };
    let (fields, shown) = field_props(app, visitor, content_type, &mut node).await?;
    let shown = shown.with_tag(content_type.cache_tag());
    Ok(NodePage {
        node,
        shown,
        fields,
        view,
        update,
        delete,
        history,
        moderation,
    })
}

async fn show_node(app: &App, visitor: &Visitor, node: Node) -> Result<Response> {
    let content_type = app.content.content_type(&node.content_type).await?;
    let workflow = app.content.workflow_of(&content_type).await?;
    let draft = node.draft.clone().filter(|draft| {
        let draft = Node {
            state: draft.state.clone(),
            published: draft.published,
            ..node.clone()
        };
        can_view_in(visitor, &draft, workflow.as_ref())
    });
    let head = head_of(app, visitor, &content_type, &node).await?;
    let mut page = node_page(app, visitor, &content_type, node).await?;
    if let (Some(draft), false) = (draft, page.moderation.is_null()) {
        page.moderation["draft"] = json!(draft.state);
        if let Some(workflow) = app.content.workflow_of(&content_type).await? {
            page.moderation["draftLabel"] = json!(state_label(&workflow, &draft.state));
        }
    }
    let tag = content_type.cache_tag();
    let visitor = Visitor {
        content_type: Some(content_type.id),
        head: Some(Arc::new(head)),
        ..visitor.clone()
    };
    let mut response = visitor.show(&page)?;
    // The search settings of the type are part of the page.
    if let Some(cache) = response.extensions_mut().get_mut::<CacheMetadata>() {
        cache.tags.insert(tag);
    }
    Ok(response)
}

/// What search engines and social sites are told about the node.
async fn head_of(
    app: &App,
    visitor: &Visitor,
    content_type: &ContentType,
    node: &Node,
) -> Result<Head> {
    let image = match image_of(node, content_type) {
        Some(id) => app
            .media
            .by_ids(&[id])
            .await?
            .first()
            .filter(|item| item.html().is_some())
            .map(Media::url),
        None => None,
    };
    Ok(Head::for_node(
        node,
        content_type,
        &visitor.site.name,
        &app.site_url,
        image,
    ))
}

/// The version that waits beside the live one.
pub(crate) async fn show_draft(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path(id): Path<i64>,
) -> Result<Response> {
    let node = app
        .content
        .load(EntityId(id))
        .await?
        .ok_or(Error::NotFound)?;
    if node.draft.is_none() {
        return Ok(Redirect::to(&node.url()).into_response());
    }
    let live = node.url();
    let content_type = app.content.content_type(&node.content_type).await?;
    let draft = app.content.latest(node).await?;
    let mut page = node_page(&app, &visitor, &content_type, draft).await?;
    page.moderation["live"] = json!(live);
    let visitor = Visitor {
        content_type: Some(content_type.id),
        ..visitor
    };
    Ok(visitor.page(page.component(), page.props()?))
}

#[derive(Deserialize)]
pub(crate) struct StateChange {
    pub(crate) state: ContentState,
    /// The revision that was being looked at.
    pub(crate) revision: i64,
    #[serde(default)]
    pub(crate) note: String,
}

/// Publishes a version, sends it back, and so on, without editing it.
pub(crate) async fn change_state(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path(id): Path<i64>,
    Json(change): Json<StateChange>,
) -> Result<Response> {
    apply_transition(&app, &visitor, id, change).await
}

/// The change of a state, with every check of a single change. The bulk
/// actions of the content list use it for each item.
pub(crate) async fn apply_transition(
    app: &App,
    visitor: &Visitor,
    id: i64,
    change: StateChange,
) -> Result<Response> {
    let live = app
        .content
        .load(EntityId(id))
        .await?
        .ok_or(Error::NotFound)?;
    let content_type = app.content.content_type(&live.content_type).await?;
    let can_edit = live
        .access(Operation::Update, &visitor.account, &visitor.permissions)
        .is_allowed();
    let Some(workflow) = app.content.workflow_of(&content_type).await? else {
        return Err(Error::Denied);
    };
    let allowed = |node: &Node| {
        can_view_in(visitor, node, Some(&workflow))
            && workflow
                .usable(std::slice::from_ref(&node.state), &visitor.permissions)
                .any(|transition| transition.to == *change.state.as_str())
    };
    let live_revision = live.revision;
    let mut node = app.content.latest(live.clone()).await?;
    // While a draft waits, the live page can still be taken offline, for
    // instance. What the draft cannot do is about the live page, which
    // starts from its own state and keeps the draft waiting.
    let on_live = live.draft.is_some()
        && allowed(&live)
        && !allowed(&node)
        && workflow
            .state(change.state.as_str())
            .is_some_and(|state| state.live);
    if !on_live && !allowed(&node) {
        return Err(Error::Denied);
    }
    // Moving content around needs the right to edit it, as with Drupal's
    // content moderation. Reviewers are the exception: whoever can publish
    // from a state, without editing, can also use their other transitions
    // from it, such as sending content back. Only the state changes then.
    // A change into a live state, such as taking content offline, needs only
    // its own transition: it decides what visitors see, as before workflows.
    let from = if on_live { &live } else { &node };
    let goes_live = workflow
        .state(change.state.as_str())
        .is_some_and(|state| state.live);
    if !can_edit && !goes_live && !publishes(&workflow, &from.state, visitor) {
        return Err(Error::Denied);
    }
    // When acting on the live page, that is what was looked at.
    let seen = if on_live {
        live_revision
    } else {
        node.revision
    };
    if seen != Some(change.revision) {
        return Err(EntityError::Conflict.into());
    }
    if on_live {
        let mut live = live;
        live.state = change.state;
        if can_edit {
            app.content.fit(&content_type, &mut live.fields).await?;
        }
        app.content
            .save_live_as(live, &visitor.account, &visitor.permissions, &change.note)
            .await?;
        return after_change(app, visitor, id).await;
    }
    node.state = change.state;
    if can_edit {
        app.content.fit(&content_type, &mut node.fields).await?;
        // If something is wrong with it, they can fix it right away.
        return save(app, visitor, node, &change.note).await;
    }
    app.content
        .save_as(node, &visitor.account, &visitor.permissions, &change.note)
        .await?;
    after_change(app, visitor, id).await
}

/// Goes back to the content after a change of state. A person who can no
/// longer view it, such as after archiving without the right to see archived
/// content, would only get an error page there, so they are sent to the list
/// of content and told what happened.
async fn after_change(app: &App, visitor: &Visitor, id: i64) -> Result<Response> {
    let visible = app
        .content
        .load(EntityId(id))
        .await?
        .is_some_and(|node| can_view(visitor, &node));
    let target = if visible {
        format!("/node/{id}")
    } else {
        "/admin/content?notice=hidden".to_owned()
    };
    Ok(Redirect::to(&target).into_response())
}

pub(crate) async fn show(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path(id): Path<i64>,
) -> Result<Response> {
    let node = app
        .content
        .load(EntityId(id))
        .await?
        .ok_or(Error::NotFound)?;
    show_node(&app, &visitor, node).await
}

/// Handles every path that is not one of the site's own pages.
pub(crate) async fn show_alias(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    method: Method,
    uri: Uri,
) -> Result<Response> {
    if method != Method::GET && method != Method::HEAD {
        return Err(Error::NotFound);
    }
    if let Some(node) = app.content.load_by_alias(uri.path()).await? {
        return show_node(&app, &visitor, node).await;
    }
    match app.views.at_path(uri.path()).await {
        Ok(view) => views::show(&app, &visitor, view, &uri).await,
        // Last, so that a redirect never hides a page.
        Err(EntityError::NotFound) => match app.content.redirect_at(uri.path()).await? {
            Some(found) => {
                // The old path answers as if it did not exist when the
                // visitor may not see where it leads.
                if let Some(id) = found.content {
                    // With the workflow, as the API does.
                    let visible = match app.content.load(id).await? {
                        Some(node) => {
                            let kind = app.content.content_type(&node.content_type).await?;
                            let workflow = app.content.workflow_of(&kind).await?;
                            can_view_in(&visitor, &node, workflow.as_ref())
                        }
                        None => false,
                    };
                    if !visible {
                        return Err(Error::NotFound);
                    }
                }
                redirect(&found)
            }
            None => Err(Error::NotFound),
        },
        Err(error) => Err(error.into()),
    }
}

fn redirect(found: &Resolved) -> Result<Response> {
    let status = StatusCode::from_u16(found.status).unwrap_or(StatusCode::MOVED_PERMANENTLY);
    // An address that cannot be a header makes no redirect, rather than one
    // without a place to go.
    let location = HeaderValue::try_from(found.location.as_str()).map_err(|_| Error::NotFound)?;
    let mut response = (status, [(header::LOCATION, location)]).into_response();
    // Search engines and browsers may keep a permanent redirect for long. The
    // page cache has no tags for it, so it is not stored there.
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    Ok(response)
}

#[derive(Deserialize)]
pub(crate) struct NodeForm {
    title: String,
    state: ContentState,
    alias: String,
    /// Make the path from the type's pattern instead of using `alias`.
    #[serde(default)]
    auto_alias: bool,
    fields: Fields,
    /// The revision that was being edited.
    revision: Option<i64>,
    #[serde(default)]
    note: String,
}

impl NodeForm {
    /// Changes the node, and returns the note to save it with.
    pub(crate) fn apply(self, node: &mut Node) -> String {
        let alias = self.alias.trim();
        node.alias = (!alias.is_empty()).then(|| alias.to_owned());
        node.title = self.title;
        node.state = self.state;
        node.fields = self.fields;
        node.revision = self.revision;
        self.note
    }
}

/// Gives the node the path that its type's pattern makes. Without a pattern,
/// or when it gives nothing, the typed path stays.
async fn generate_alias(app: &App, content_type: &ContentType, node: &mut Node) -> Result<()> {
    if let Some(alias) = app.content.pattern_alias(content_type, node).await? {
        node.alias = Some(alias);
    }
    Ok(())
}

/// Where the form for a node is, and where it is sent.
fn form_url(node: &Node) -> String {
    match node.id {
        Some(id) => format!("/node/{id}/edit"),
        None => format!("/node/add/{}", node.content_type),
    }
}

async fn form_props(
    app: &App,
    visitor: &Visitor,
    content_type: &ContentType,
    node: &Node,
) -> Result<Value> {
    // The ways to save moderated content. Other content is published or not.
    let states = match app.content.workflow_of(content_type).await? {
        Some(workflow) => {
            let from = app.content.states_to_leave(node, &workflow).await?;
            Some(changes(visitor, &workflow, &from, false))
        }
        None => None,
    };
    let chosen: Vec<_> = app
        .media
        .by_ids(&referenced_ids(&node.fields))
        .await?
        .iter()
        .map(media::props)
        .collect();
    // The titles of the content that fields refer to, if the editor may see it.
    let wanted: Vec<_> = referenced_ids(&node.fields).iter().map(|id| id.0).collect();
    let linked: Vec<_> = app
        .content
        .load_many(&wanted)
        .await?
        .iter()
        .filter(|other| can_view(visitor, other))
        .map(|other| json!({ "id": other.id, "title": other.title }))
        .collect();
    let mut fields = Vec::new();
    for field in &content_type.fields {
        let Some(field_type) = app.content.field_types.get(&field.field_type) else {
            continue;
        };
        let options = match &field.vocabulary {
            Some(vocabulary) => app.content.terms(vocabulary).await?,
            None => vec![],
        };
        let options: Vec<_> = options
            .iter()
            .map(|term| json!({ "id": term.id, "name": term.name }))
            .collect();
        fields.push(json!({
            "name": field.name,
            "label": field.label,
            "required": field.required,
            "multiple": field.multiple,
            "widget": field_type.widget(),
            "options": options,
            "choices": field.options,
            "contentTypes": field.content_types,
        }));
    }
    // Paths are made by the pattern for new content, and for content whose path
    // is what the pattern would make now.
    let auto_alias = content_type.path_pattern.is_some()
        && (node.id.is_none()
            || node.alias.is_none()
            || app.content.pattern_alias(content_type, node).await? == node.alias);
    Ok(json!({
        "action": form_url(node),
        "pattern": content_type.path_pattern,
        "autoAlias": auto_alias,
        "type": { "id": content_type.id, "label": content_type.label, "fields": fields },
        "states": states,
        "media": chosen,
        "content": linked,
        "node": {
            "id": node.id,
            "title": node.title,
            "state": node.state,
            "alias": node.alias.as_deref().unwrap_or_default(),
            "fields": node.fields,
            "revision": node.revision,
        },
    }))
}

/// Saves the node, if the visitor may give it the state it has. Everything that
/// changes content goes through here, after checking access to the content.
async fn save(app: &App, visitor: &Visitor, node: Node, note: &str) -> Result<Response> {
    save_with(app, visitor, node, note, None).await
}

/// `restoring` is the ID of an earlier version that is being restored.
async fn save_with(
    app: &App,
    visitor: &Visitor,
    node: Node,
    note: &str,
    restoring: Option<i64>,
) -> Result<Response> {
    let content_type = app.content.content_type(&node.content_type).await?;
    let saved = match restoring {
        Some(revision) => {
            app.content
                .restore_as(
                    node.clone(),
                    revision,
                    &visitor.account,
                    &visitor.permissions,
                )
                .await
        }
        None => {
            app.content
                .save_as(node.clone(), &visitor.account, &visitor.permissions, note)
                .await
        }
    };
    let errors = match saved {
        Ok(id) => {
            let saved = app.content.load(id).await?.ok_or(Error::NotFound)?;
            let url = match saved.draft {
                Some(_) => format!("/node/{id}/draft"),
                None => saved.url(),
            };
            return Ok(Redirect::to(&url).into_response());
        }
        Err(EntityError::Invalid(errors)) => errors,
        Err(error @ EntityError::Conflict) => {
            BTreeMap::from([("form".to_owned(), error.to_string())])
        }
        Err(error) => return Err(error.into()),
    };
    let visitor = Visitor {
        url: form_url(&node),
        ..visitor.clone()
    };
    let props = form_props(app, &visitor, &content_type, &node).await?;
    Ok(visitor.invalid("NodeForm", props, &errors))
}

pub(crate) async fn choose_type(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
) -> Result<Response> {
    let types: Vec<_> = app
        .content
        .types()
        .await?
        .into_iter()
        .filter(|content_type| {
            content_type
                .create_access(&visitor.permissions)
                .is_allowed()
        })
        .map(|content_type| json!({ "id": content_type.id, "label": content_type.label }))
        .collect();
    if types.is_empty() {
        return Err(Error::Denied);
    }
    Ok(visitor.page("NodeAdd", json!({ "types": types })))
}

pub(crate) async fn creatable(app: &App, visitor: &Visitor, id: &str) -> Result<ContentType> {
    let content_type = app.content.content_type(id).await?;
    if content_type
        .create_access(&visitor.permissions)
        .is_allowed()
    {
        Ok(content_type)
    } else {
        Err(Error::Denied)
    }
}

pub(crate) async fn new(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path(type_id): Path<String>,
) -> Result<Response> {
    let content_type = creatable(&app, &visitor, &type_id).await?;
    let mut node = Node::new(type_id, visitor.account.id());
    node.state = match app.content.workflow_of(&content_type).await? {
        Some(workflow) => workflow.initial_state(),
        None => ContentState::published(),
    };
    let props = form_props(&app, &visitor, &content_type, &node).await?;
    Ok(visitor.page("NodeForm", props))
}

pub(crate) async fn create(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path(type_id): Path<String>,
    Json(form): Json<NodeForm>,
) -> Result<Response> {
    let content_type = creatable(&app, &visitor, &type_id).await?;
    let mut node = Node::new(type_id, visitor.account.id());
    let auto = form.auto_alias;
    let note = form.apply(&mut node);
    if auto {
        generate_alias(&app, &content_type, &mut node).await?;
    }
    save(&app, &visitor, node, &note).await
}

pub(crate) async fn load_for(
    app: &App,
    visitor: &Visitor,
    id: i64,
    operation: Operation,
) -> Result<Node> {
    let node = app
        .content
        .load(EntityId(id))
        .await?
        .ok_or(Error::NotFound)?;
    let content_type = app.content.content_type(&node.content_type).await?;
    let workflow = app.content.workflow_of(&content_type).await?;
    if node
        .access_in(
            operation,
            &visitor.account,
            &visitor.permissions,
            workflow.as_ref(),
        )
        .is_allowed()
    {
        Ok(node)
    } else {
        Err(Error::Denied)
    }
}

/// The version of a node to continue from.
pub(crate) async fn load_version(
    app: &App,
    visitor: &Visitor,
    id: i64,
    operation: Operation,
) -> Result<(ContentType, Node)> {
    let node = load_for(app, visitor, id, operation).await?;
    Ok(app.content.version_to_edit(node).await?)
}

pub(crate) async fn edit(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path(id): Path<i64>,
) -> Result<Response> {
    let (content_type, mut node) = load_version(&app, &visitor, id, Operation::Update).await?;
    app.content.fit(&content_type, &mut node.fields).await?;
    let props = form_props(&app, &visitor, &content_type, &node).await?;
    Ok(visitor.page("NodeForm", props))
}

pub(crate) async fn update(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path(id): Path<i64>,
    Json(form): Json<NodeForm>,
) -> Result<Response> {
    let (content_type, mut node) = load_version(&app, &visitor, id, Operation::Update).await?;
    let auto = form.auto_alias;
    let note = form.apply(&mut node);
    if auto {
        generate_alias(&app, &content_type, &mut node).await?;
    }
    save(&app, &visitor, node, &note).await
}

pub(crate) async fn delete(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path(id): Path<i64>,
) -> Result<Redirect> {
    let node = load_for(&app, &visitor, id, Operation::Delete).await?;
    app.content.delete_as(&node, visitor.account.id()).await?;
    tracing::info!(target: "audit", user = crate::admin::actor(&visitor), node = id, "content deleted");
    Ok(Redirect::to("/"))
}

pub(crate) fn revision_props(
    revision: &Revision,
    current: &Node,
    workflow: Option<&Workflow>,
) -> Value {
    let label = match workflow {
        Some(workflow) => state_label(workflow, &revision.node.state),
        None => crate::workflow::plain_label(&revision.node.state),
    };
    json!({
        "id": revision.id,
        "title": revision.node.title,
        "state": revision.node.state,
        "stateLabel": label,
        "author": revision.author,
        "created": revision.created,
        "note": revision.note,
        "isCurrent": current.revision == Some(revision.id),
    })
}

#[derive(Deserialize)]
pub(crate) struct HistoryPage {
    #[serde(default)]
    page: Option<i64>,
}

pub(crate) async fn history(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path(id): Path<i64>,
    Query(paging): Query<HistoryPage>,
) -> Result<Response> {
    let node = load_for(&app, &visitor, id, Operation::ViewHistory).await?;
    let content_type = app.content.content_type(&node.content_type).await?;
    let workflow = app.content.workflow_of(&content_type).await?;
    // Whether a version can be seen depends on its being published, and on
    // nothing else that differs between versions of the node.
    let sees = |published| {
        can_view_in(
            &visitor,
            &Node {
                published,
                state: if published {
                    ContentState::published()
                } else {
                    ContentState::draft()
                },
                ..node.clone()
            },
            None,
        )
    };
    let seen_states: Vec<String> = workflow.as_ref().map_or_else(Vec::new, |workflow| {
        workflow
            .states_viewable(&visitor.account, &visitor.permissions)
            .iter()
            .map(|state| state.as_str().to_owned())
            .collect()
    });
    let (revisions, page, pages) = app
        .content
        .history_page(&node, paging.page.unwrap_or(1), sees(false), &seen_states)
        .await?;
    let revisions: Vec<_> = revisions
        .iter()
        .filter(|revision| can_view_in(&visitor, &revision.node, workflow.as_ref()))
        .map(|revision| revision_props(revision, &node, workflow.as_ref()))
        .collect();
    Ok(visitor.page(
        "History",
        json!({ "node": summary(&node), "revisions": revisions, "page": page, "pages": pages }),
    ))
}

/// An earlier version can be a draft that not everyone may see.
pub(crate) fn can_view(visitor: &Visitor, node: &Node) -> bool {
    can_view_in(visitor, node, None)
}

/// Like `can_view`, with the workflow of the node's content type, which gives
/// whoever holds a transition out of the node's state the right to see it.
pub(crate) fn can_view_in(visitor: &Visitor, node: &Node, workflow: Option<&Workflow>) -> bool {
    node.access_in(
        Operation::View,
        &visitor.account,
        &visitor.permissions,
        workflow,
    )
    .is_allowed()
}

pub(crate) async fn load_revision(
    app: &App,
    visitor: &Visitor,
    node: &Node,
    revision: i64,
) -> Result<Revision> {
    let revision = app
        .content
        .revision(node, revision)
        .await?
        .ok_or(Error::NotFound)?;
    let content_type = app.content.content_type(&node.content_type).await?;
    let workflow = app.content.workflow_of(&content_type).await?;
    if can_view_in(visitor, &revision.node, workflow.as_ref()) {
        Ok(revision)
    } else {
        Err(Error::Denied)
    }
}

pub(crate) async fn show_revision(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path((id, revision)): Path<(i64, i64)>,
) -> Result<Response> {
    let node = load_for(&app, &visitor, id, Operation::ViewHistory).await?;
    let mut revision = load_revision(&app, &visitor, &node, revision).await?;
    let content_type = app.content.content_type(&node.content_type).await?;
    let can_restore = node
        .access(Operation::Restore, &visitor.account, &visitor.permissions)
        .is_allowed();
    let (fields, _) = field_props(&app, &visitor, &content_type, &mut revision.node).await?;
    let workflow = app.content.workflow_of(&content_type).await?;
    let props = json!({
        "node": summary(&node),
        "fields": fields,
        "revision": revision_props(&revision, &node, workflow.as_ref()),
        "canRestore": can_restore,
    });
    Ok(visitor.page("Revision", props))
}

/// Brings back the title and fields. The path, and whether the node is
/// published, stay as they are now. Moderated content gets a new draft.
pub(crate) async fn restore(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path((id, revision)): Path<(i64, i64)>,
) -> Result<Response> {
    let (content_type, node) = load_version(&app, &visitor, id, Operation::Restore).await?;
    let revision = load_revision(&app, &visitor, &node, revision).await?;
    // What is being restored, which is also what the form shows if the
    // restored version is not valid any more.
    let (node, _) = app.content.restored(node, revision.id).await?;
    if let Some(workflow) = app.content.workflow_of(&content_type).await? {
        let from = app.content.states_to_leave(&node, &workflow).await?;
        let possible = workflow
            .usable(&from, &visitor.permissions)
            .any(|transition| transition.to == workflow.initial);
        if !possible {
            let message = format!(
                "This version cannot be restored: restoring makes a new version in the state \
                “{}”, and you cannot move this content there from where it is now.",
                state_label(&workflow, &node.state)
            );
            return Err(EntityError::invalid("state", message).into());
        }
    }
    save_with(&app, &visitor, node, "", Some(revision.id)).await
}
