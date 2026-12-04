use std::collections::BTreeMap;

use axum::{
    Extension, Json,
    extract::{Path, State},
    http::{Method, Uri},
    response::{IntoResponse, Redirect, Response},
};
use rustpal_core::{Access, CacheMetadata, EntityId, FieldValue, Renderable};
use rustpal_entity::{
    ACCESS_CONTENT, ContentType, Error as EntityError, Fields, NODE_LIST_TAG, Node, Operation,
    References, Revision, State as ContentState, Term, referenced_ids,
};
use rustpal_layout::LinkTarget;
use rustpal_media::Media;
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
    /// Cache tags of everything shown besides the node.
    tags: Vec<String>,
    fields: Vec<Value>,
    view: Access,
    update: Access,
    delete: Access,
    history: Access,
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
        }))
    }
    fn cache_metadata(&self) -> CacheMetadata {
        let mut cache = [&self.view, &self.update, &self.delete, &self.history]
            .into_iter()
            .fold(CacheMetadata::default(), |cache, access| {
                cache.merge(access.cache.clone())
            });
        cache.tags.extend(self.tags.iter().cloned());
        cache
    }
}

/// The node's values, ready to show, and the cache tags of what they refer to.
async fn field_props(
    app: &App,
    content_type: &ContentType,
    node: &mut Node,
) -> Result<(Vec<Value>, Vec<String>)> {
    let References { terms, media } = app.content.fit(content_type, &mut node.fields).await?;
    let media = app.media.by_ids(&media).await?;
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
                .map(media::props)
                .collect();
            let values: Vec<_> = values
                .iter()
                .map(|value| match value {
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
            }))
        })
        .collect();
    let tags = terms
        .iter()
        .map(Term::cache_tag)
        .chain(media.iter().map(Media::cache_tag));
    Ok((fields, tags.collect()))
}

async fn show_node(app: &App, visitor: &Visitor, mut node: Node) -> Result<Response> {
    let access = |operation| node.access(operation, &visitor.account, &visitor.permissions);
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
    let content_type = app.content.content_type(&node.content_type).await?;
    let (fields, mut tags) = field_props(app, &content_type, &mut node).await?;
    tags.push(content_type.cache_tag());
    let visitor = Visitor {
        content_type: Some(content_type.id),
        ..visitor.clone()
    };
    visitor.show(&NodePage {
        node,
        tags,
        fields,
        view,
        update,
        delete,
        history,
    })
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
    match app.content.load_by_alias(uri.path()).await? {
        Some(node) => show_node(&app, &visitor, node).await,
        None => views::show(&app, &visitor, app.views.at_path(uri.path()).await?, &uri).await,
    }
}

#[derive(Deserialize)]
pub(crate) struct NodeForm {
    title: String,
    state: ContentState,
    alias: String,
    fields: Fields,
    /// The revision that was being edited.
    revision: Option<i64>,
}

impl NodeForm {
    fn apply(self, node: &mut Node) {
        let alias = self.alias.trim();
        node.alias = (!alias.is_empty()).then(|| alias.to_owned());
        node.title = self.title;
        node.state = self.state;
        node.fields = self.fields;
        node.revision = self.revision;
    }
}

/// Where the form for a node is, and where it is sent.
fn form_url(node: &Node) -> String {
    match node.id {
        Some(id) => format!("/node/{id}/edit"),
        None => format!("/node/add/{}", node.content_type),
    }
}

async fn form_props(app: &App, content_type: &ContentType, node: &Node) -> Result<Value> {
    let chosen: Vec<_> = app
        .media
        .by_ids(&referenced_ids(&node.fields))
        .await?
        .iter()
        .map(media::props)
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
        }));
    }
    Ok(json!({
        "action": form_url(node),
        "type": { "label": content_type.label, "fields": fields },
        "media": chosen,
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

async fn save(app: &App, visitor: &Visitor, node: Node) -> Result<Response> {
    let errors = match app.content.save(node.clone(), visitor.account.id()).await {
        Ok(id) => {
            let saved = app.content.load(id).await?.ok_or(Error::NotFound)?;
            return Ok(Redirect::to(&saved.url()).into_response());
        }
        Err(EntityError::Invalid(errors)) => errors,
        Err(error @ EntityError::Conflict) => {
            BTreeMap::from([("form".to_owned(), error.to_string())])
        }
        Err(error) => return Err(error.into()),
    };
    let content_type = app.content.content_type(&node.content_type).await?;
    let visitor = Visitor {
        url: form_url(&node),
        ..visitor.clone()
    };
    let props = form_props(app, &content_type, &node).await?;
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

async fn creatable(app: &App, visitor: &Visitor, id: &str) -> Result<ContentType> {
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
    node.state = if content_type.moderated {
        ContentState::Draft
    } else {
        ContentState::Published
    };
    Ok(visitor.page("NodeForm", form_props(&app, &content_type, &node).await?))
}

pub(crate) async fn create(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path(type_id): Path<String>,
    Json(form): Json<NodeForm>,
) -> Result<Response> {
    creatable(&app, &visitor, &type_id).await?;
    let mut node = Node::new(type_id, visitor.account.id());
    form.apply(&mut node);
    save(&app, &visitor, node).await
}

async fn load_for(app: &App, visitor: &Visitor, id: i64, operation: Operation) -> Result<Node> {
    let node = app
        .content
        .load(EntityId(id))
        .await?
        .ok_or(Error::NotFound)?;
    if node
        .access(operation, &visitor.account, &visitor.permissions)
        .is_allowed()
    {
        Ok(node)
    } else {
        Err(Error::Denied)
    }
}

pub(crate) async fn edit(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path(id): Path<i64>,
) -> Result<Response> {
    let mut node = load_for(&app, &visitor, id, Operation::Update).await?;
    let content_type = app.content.content_type(&node.content_type).await?;
    app.content.fit(&content_type, &mut node.fields).await?;
    Ok(visitor.page("NodeForm", form_props(&app, &content_type, &node).await?))
}

pub(crate) async fn update(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path(id): Path<i64>,
    Json(form): Json<NodeForm>,
) -> Result<Response> {
    let mut node = load_for(&app, &visitor, id, Operation::Update).await?;
    form.apply(&mut node);
    save(&app, &visitor, node).await
}

pub(crate) async fn delete(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path(id): Path<i64>,
) -> Result<Redirect> {
    let node = load_for(&app, &visitor, id, Operation::Delete).await?;
    app.content.delete(&node).await?;
    Ok(Redirect::to("/"))
}

fn revision_props(revision: &Revision, current: &Node) -> Value {
    json!({
        "id": revision.id,
        "title": revision.node.title,
        "state": revision.node.state,
        "author": revision.author,
        "created": revision.created,
        "isCurrent": current.revision == Some(revision.id),
    })
}

pub(crate) async fn history(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path(id): Path<i64>,
) -> Result<Response> {
    let node = load_for(&app, &visitor, id, Operation::ViewHistory).await?;
    let revisions: Vec<_> = app
        .content
        .history(&node)
        .await?
        .iter()
        .filter(|revision| can_view(&visitor, &revision.node))
        .map(|revision| revision_props(revision, &node))
        .collect();
    Ok(visitor.page(
        "History",
        json!({ "node": summary(&node), "revisions": revisions }),
    ))
}

/// An earlier version can be a draft that not everyone may see.
fn can_view(visitor: &Visitor, node: &Node) -> bool {
    node.access(Operation::View, &visitor.account, &visitor.permissions)
        .is_allowed()
}

async fn load_revision(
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
    if can_view(visitor, &revision.node) {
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
    let (fields, _) = field_props(&app, &content_type, &mut revision.node).await?;
    let props = json!({
        "node": summary(&node),
        "fields": fields,
        "revision": revision_props(&revision, &node),
        "canRestore": can_restore,
    });
    Ok(visitor.page("Revision", props))
}

/// Brings back the title and fields. The path, and whether the node is
/// published, stay as they are now.
pub(crate) async fn restore(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path((id, revision)): Path<(i64, i64)>,
) -> Result<Response> {
    let mut node = load_for(&app, &visitor, id, Operation::Restore).await?;
    let revision = load_revision(&app, &visitor, &node, revision).await?;
    let content_type = app.content.content_type(&node.content_type).await?;
    node.title = revision.node.title;
    node.fields = revision.node.fields;
    app.content.fit(&content_type, &mut node.fields).await?;
    save(&app, &visitor, node).await
}
