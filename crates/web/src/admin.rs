use std::collections::BTreeMap;

use axum::{
    Extension, Json,
    extract::{Path, Query, State},
    response::{IntoResponse, Redirect, Response},
};
use drust_auth::{
    ADMINISTER_PERMISSIONS, ADMINISTER_USERS, Error as AuthError, Grants, PermissionId,
    PermissionRegistry, Role, RoleId, Roles, User, UserId, UserSummary, VIEW_PROFILES,
};
use drust_core::{EntityId, FieldValue};
use drust_entity::{
    ADMINISTER_CONTENT_TYPES, AccountSettings, ContentQuery, ContentType, Error as EntityError,
    Fields, Node, Operation, PROFILE_FIELD_TYPES, State as ContentState, referenced_ids,
    visible_filter,
};
use drust_extend::SiteDefinition;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    App, Error, Result,
    node::{StateChange, apply_transition, can_view, can_view_in, summary},
    visitor::Visitor,
};

#[derive(Deserialize)]
pub(crate) struct ContentFilter {
    /// Only content whose newest version is in this state.
    #[serde(default)]
    state: Option<String>,
    /// Part of the title.
    #[serde(default)]
    q: Option<String>,
    /// Only content of this type.
    #[serde(default, rename = "type")]
    kind: Option<String>,
    #[serde(default)]
    page: Option<i64>,
    /// Why the visitor was sent here: `hidden` after a change that took the
    /// content out of their sight.
    #[serde(default)]
    notice: Option<String>,
}

/// An empty box in a form is no filter.
fn filled(value: &Option<String>) -> Option<&str> {
    value
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

/// What a bulk action did, for the page that follows it.
struct Report {
    done: usize,
    action: String,
    refused: Vec<Value>,
}

const HIDDEN_NOTICE: &str = "Your change was saved. You cannot view the content in its new state, \
    so it is not shown here.";

/// Content the visitor can change or review.
pub(crate) async fn content(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Query(filter): Query<ContentFilter>,
) -> Result<Response> {
    if visitor.user.is_none() {
        return Err(Error::Denied);
    }
    Ok(visitor.page(
        "AdminContent",
        content_props(&app, &visitor, &filter, None).await?,
    ))
}

async fn content_props(
    app: &App,
    visitor: &Visitor,
    filter: &ContentFilter,
    report: Option<Report>,
) -> Result<Value> {
    let types = app.content.types().await?;
    let workflows = app.content.workflows().await?;
    let state = filled(&filter.state).map(ContentState::new);
    let kind = filled(&filter.kind).map(str::to_owned);
    let visible = visible_filter(
        state.is_some(),
        &visitor.account,
        &visitor.permissions,
        &types,
        &workflows,
    );
    let list = ContentQuery {
        text: filled(&filter.q).map(str::to_owned),
        types: kind.clone().into_iter().collect(),
        state: state.clone(),
        page: filter.page.unwrap_or(1),
    };
    let found = app.content.list(&list, &visible).await?;
    let workflow_of = |node: &Node| {
        let kind = types.iter().find(|kind| kind.id == node.content_type)?;
        let id = kind.workflow.as_ref()?;
        workflows.iter().find(|workflow| workflow.id == *id)
    };
    let ids: Vec<i64> = found
        .nodes
        .iter()
        .filter_map(|node| node.id.map(|id| id.0))
        .collect();
    let scheduled = app.content.next_schedules(&ids).await?;
    let nodes: Vec<_> = found
        .nodes
        .iter()
        .map(|node| {
            let workflow = workflow_of(node);
            let newest = node
                .draft
                .as_ref()
                .map_or(&node.state, |draft| &draft.state);
            // What the server will accept is decided again for each item.
            let transitions: Vec<_> = workflow
                .map(|workflow| {
                    let mut seen: Vec<&str> = Vec::new();
                    workflow
                        .usable(std::slice::from_ref(newest), &visitor.permissions)
                        .filter(|transition| {
                            let new = !seen.contains(&transition.to.as_str());
                            seen.push(&transition.to);
                            new
                        })
                        .map(|transition| {
                            let label = workflow
                                .state(&transition.to)
                                .map_or(transition.to.clone(), |state| state.label.clone());
                            json!({ "state": transition.to, "label": label })
                        })
                        .collect()
                })
                .unwrap_or_default();
            let mut props = summary(node);
            props["draft"] = json!(node.draft.as_ref().map(|draft| &draft.state));
            props["revision"] = json!(
                node.draft
                    .as_ref()
                    .map(|draft| draft.revision)
                    .or(node.revision)
            );
            props["canEdit"] = json!(
                node.access_in(
                    Operation::Update,
                    &visitor.account,
                    &visitor.permissions,
                    workflow
                )
                .is_allowed()
            );
            props["canDelete"] = json!(
                node.access_in(
                    Operation::Delete,
                    &visitor.account,
                    &visitor.permissions,
                    workflow
                )
                .is_allowed()
            );
            props["transitions"] = json!(transitions);
            props["scheduled"] = json!(
                scheduled
                    .iter()
                    .find(|(id, _)| Some(*id) == node.id.map(|id| id.0))
                    .map(|(_, at)| at)
            );
            props
        })
        .collect();
    let mut states = Vec::new();
    for workflow in &workflows {
        for state in &workflow.states {
            if !states.iter().any(|(id, _)| *id == state.id) {
                states.push((state.id.clone(), state.label.clone()));
            }
        }
    }
    let states: Vec<_> = states
        .iter()
        .map(|(id, label)| json!({ "id": id, "label": label }))
        .collect();
    let kinds: Vec<_> = types
        .iter()
        .map(|kind| json!({ "id": kind.id, "label": kind.label }))
        .collect();
    Ok(json!({
        "nodes": nodes,
        "state": state,
        "states": states,
        "q": filled(&filter.q),
        "type": kind,
        "types": kinds,
        "notice": (filter.notice.as_deref() == Some("hidden")).then_some(HIDDEN_NOTICE),
        "total": found.total,
        "page": found.page,
        "pages": found.pages,
        "report": report.map(|report| json!({
            "done": report.done,
            "action": report.action,
            "refused": report.refused,
        })),
    }))
}

/// The most items that one bulk action takes.
const BULK_LIMIT: usize = 100;

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum BulkAction {
    Delete,
    Transition,
}

#[derive(Deserialize)]
pub(crate) struct BulkItem {
    id: i64,
    /// The version that was on the list.
    revision: i64,
}

#[derive(Deserialize)]
pub(crate) struct Bulk {
    action: BulkAction,
    /// The state to change to, for a transition.
    #[serde(default)]
    state: Option<ContentState>,
    items: Vec<BulkItem>,
}

/// Why something was not done, in plain words.
fn reason(error: &Error) -> String {
    match error {
        Error::Denied | Error::Entity(EntityError::Denied) => {
            "You are not allowed to do this.".to_owned()
        }
        Error::NotFound | Error::Entity(EntityError::NotFound) => {
            "It does not exist any more.".to_owned()
        }
        Error::Entity(EntityError::Conflict) => {
            "Someone else changed it. Open it and try again.".to_owned()
        }
        Error::Entity(EntityError::Invalid(errors)) => {
            let messages: Vec<&str> = errors.values().map(String::as_str).collect();
            format!("It cannot be saved as it is: {}", messages.join(" "))
        }
        other => {
            tracing::error!(error = ?other, "bulk action failed");
            "Something went wrong.".to_owned()
        }
    }
}

/// Publishes, unpublishes or deletes several pieces of content. Every item is
/// checked as a single change would be, and the others carry on when one is
/// refused.
pub(crate) async fn bulk(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Json(bulk): Json<Bulk>,
) -> Result<Response> {
    if visitor.user.is_none() {
        return Err(Error::Denied);
    }
    if bulk.items.is_empty() {
        return Err(EntityError::invalid("form", "Choose at least one item.").into());
    }
    if bulk.items.len() > BULK_LIMIT {
        let message = format!("Choose at most {BULK_LIMIT} items at a time.");
        return Err(EntityError::invalid("form", message).into());
    }
    let target = match (&bulk.action, bulk.state) {
        (BulkAction::Transition, Some(state)) => Some(state),
        (BulkAction::Transition, None) => {
            return Err(EntityError::invalid("form", "Choose what to do.").into());
        }
        (BulkAction::Delete, _) => None,
    };
    let mut done = 0;
    let mut refused = Vec::new();
    let mut seen = Vec::new();
    for item in &bulk.items {
        if seen.contains(&item.id) {
            continue;
        }
        seen.push(item.id);
        // Only content that the visitor may view is named, or even said to
        // exist: for the rest there is only its number and one reason.
        let Some(title) = viewable_title(&app, &visitor, item.id).await? else {
            refused.push(json!({
                "id": item.id,
                "title": Value::Null,
                "reason": "You cannot change this, or it does not exist.",
            }));
            continue;
        };
        let result = bulk_one(&app, &visitor, item, target.as_ref()).await;
        match result {
            Ok(()) => done += 1,
            Err(error) => refused.push(json!({
                "id": item.id,
                "title": title,
                "reason": reason(&error),
            })),
        }
    }
    let action = match &target {
        None => "deleted".to_owned(),
        Some(state) => {
            let label = app
                .content
                .workflows()
                .await?
                .iter()
                .find_map(|workflow| {
                    workflow
                        .state(state.as_str())
                        .map(|state| state.label.clone())
                })
                .unwrap_or_else(|| state.to_string());
            format!("moved to “{label}”")
        }
    };
    let filter = ContentFilter {
        state: None,
        q: None,
        kind: None,
        page: None,
        notice: None,
    };
    let report = Report {
        done,
        action,
        refused,
    };
    // The page that follows is the list, not the address of this change.
    let visitor = Visitor {
        url: "/admin/content".to_owned(),
        ..visitor
    };
    let props = content_props(&app, &visitor, &filter, Some(report)).await?;
    Ok(visitor.page("AdminContent", props))
}

/// The title of the newest version, if the visitor may view it.
async fn viewable_title(app: &App, visitor: &Visitor, id: i64) -> Result<Option<String>> {
    let Some(node) = app.content.load(EntityId(id)).await? else {
        return Ok(None);
    };
    let content_type = app.content.content_type(&node.content_type).await?;
    let workflow = app.content.workflow_of(&content_type).await?;
    let newest = app.content.latest(node).await?;
    Ok(can_view_in(visitor, &newest, workflow.as_ref()).then_some(newest.title))
}

async fn bulk_one(
    app: &App,
    visitor: &Visitor,
    item: &BulkItem,
    target: Option<&ContentState>,
) -> Result<()> {
    let node = app
        .content
        .load(EntityId(item.id))
        .await?
        .ok_or(Error::NotFound)?;
    let newest = node
        .draft
        .as_ref()
        .map_or(node.revision, |draft| Some(draft.revision));
    if newest != Some(item.revision) {
        return Err(EntityError::Conflict.into());
    }
    let Some(state) = target else {
        let content_type = app.content.content_type(&node.content_type).await?;
        let workflow = app.content.workflow_of(&content_type).await?;
        let access = node.access_in(
            Operation::Delete,
            &visitor.account,
            &visitor.permissions,
            workflow.as_ref(),
        );
        if !access.is_allowed() {
            return Err(Error::Denied);
        }
        app.content.delete(&node).await?;
        tracing::info!(target: "audit", user = actor(visitor), node = item.id, "content deleted");
        return Ok(());
    };
    let change = |revision| StateChange {
        state: state.clone(),
        revision,
        note: String::new(),
    };
    let mut result = apply_transition(app, visitor, item.id, change(item.revision)).await;
    // A change to the live page, while a draft waits, starts from the live
    // version.
    // version. Only if nothing changed meanwhile: otherwise the choice made
    // on the list would be applied to another version.
    if matches!(result, Err(Error::Entity(EntityError::Conflict)))
        && let Some(live) = node.revision
    {
        let again = app
            .content
            .load(EntityId(item.id))
            .await?
            .ok_or(Error::NotFound)?;
        let unchanged = again.revision == node.revision
            && again.draft.as_ref().map(|draft| draft.revision)
                == node.draft.as_ref().map(|draft| draft.revision);
        if unchanged {
            result = apply_transition(app, visitor, item.id, change(live)).await;
        }
    }
    let response = result?;
    if response.status().is_redirection() {
        Ok(())
    } else {
        // Saving it as it is did not work, such as when a field is missing.
        Err(EntityError::invalid("form", "Open it to see what is missing.").into())
    }
}

/// Who is doing something, for audit events.
pub(crate) fn actor(visitor: &Visitor) -> Option<&str> {
    visitor.user.as_ref().map(|user| user.name.as_str())
}

async fn type_props(app: &App) -> Result<Value> {
    let field_types: Vec<_> = app
        .content
        .field_types
        .iter()
        .map(|field_type| json!({ "id": field_type.id(), "label": field_type.label() }))
        .collect();
    Ok(json!({
        "types": app.content.types().await?,
        "fieldTypes": field_types,
        "vocabularies": app.content.vocabularies().await?,
        "imageStyles": app.media.styles().await?,
        "workflows": app.content.workflows().await?,
    }))
}

pub(crate) async fn types(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
) -> Result<Response> {
    visitor.require(&ADMINISTER_CONTENT_TYPES)?;
    Ok(visitor.page("AdminTypes", type_props(&app).await?))
}

pub(crate) async fn create_type(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Json(content_type): Json<ContentType>,
) -> Result<Response> {
    visitor.require(&ADMINISTER_CONTENT_TYPES)?;
    match app.content.create_type(&content_type).await {
        Ok(()) => Ok(Redirect::to("/admin/types").into_response()),
        Err(EntityError::Invalid(errors)) => {
            Ok(visitor.invalid("AdminTypes", type_props(&app).await?, &errors))
        }
        Err(error) => Err(error.into()),
    }
}

async fn edit_type_props(app: &App, id: &str) -> Result<Value> {
    let mut props = type_props(app).await?;
    props["type"] = json!(app.content.content_type(id).await?);
    Ok(props)
}

pub(crate) async fn edit_type(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path(id): Path<String>,
) -> Result<Response> {
    visitor.require(&ADMINISTER_CONTENT_TYPES)?;
    Ok(visitor.page("AdminType", edit_type_props(&app, &id).await?))
}

/// Deletes a content type, unless something uses it.
pub(crate) async fn delete_type(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path(id): Path<String>,
) -> Result<Response> {
    visitor.require(&ADMINISTER_CONTENT_TYPES)?;
    match app.content.delete_type(&id).await {
        Ok(()) => {
            tracing::info!(target: "audit", user = actor(&visitor), content_type = id, "content type deleted");
            Ok(Redirect::to("/admin/types").into_response())
        }
        Err(EntityError::Invalid(errors)) => {
            let visitor = Visitor {
                url: format!("/admin/types/{id}"),
                ..visitor
            };
            // Shown beside the delete button, not with the form's own errors.
            let errors = errors
                .into_iter()
                .map(|(key, message)| {
                    (
                        if key == "form" {
                            "delete".to_owned()
                        } else {
                            key
                        },
                        message,
                    )
                })
                .collect();
            Ok(visitor.invalid("AdminType", edit_type_props(&app, &id).await?, &errors))
        }
        Err(error) => Err(error.into()),
    }
}

#[derive(Deserialize)]
pub(crate) struct TypeChange {
    /// The content type as it was when the form was opened.
    original: ContentType,
    changed: ContentType,
}

pub(crate) async fn update_type(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path(id): Path<String>,
    Json(change): Json<TypeChange>,
) -> Result<Response> {
    visitor.require(&ADMINISTER_CONTENT_TYPES)?;
    if change.original.id != id {
        return Err(Error::NotFound);
    }
    let errors = match app
        .content
        .update_type(&change.original, &change.changed)
        .await
    {
        Ok(()) => return Ok(Redirect::to("/admin/types").into_response()),
        Err(EntityError::Invalid(errors)) => errors,
        Err(EntityError::Conflict) => {
            let message = "Someone else has changed this content type since you opened it.";
            BTreeMap::from([("form".to_owned(), message.to_owned())])
        }
        Err(error) => return Err(error.into()),
    };
    Ok(visitor.invalid("AdminType", edit_type_props(&app, &id).await?, &errors))
}

#[derive(Deserialize)]
pub(crate) struct PathUpdate {
    /// Leave the paths that content already has.
    only_missing: bool,
}

/// Starts giving existing content the paths of the type's pattern.
pub(crate) async fn regenerate_paths(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path(id): Path<String>,
    Json(update): Json<PathUpdate>,
) -> Result<Response> {
    visitor.require(&ADMINISTER_CONTENT_TYPES)?;
    let content_type = app.content.content_type(&id).await?;
    if content_type.path_pattern.is_none() {
        let errors = BTreeMap::from([(
            "form".to_owned(),
            "Save a path pattern for this content type first.".to_owned(),
        )]);
        return Ok(visitor.invalid("AdminType", edit_type_props(&app, &id).await?, &errors));
    }
    crate::path_job::start(&app.db, &id, update.only_missing).await?;
    tracing::info!(target: "audit", user = actor(&visitor), content_type = id, "paths of content queued for update");
    Ok(Redirect::to(&format!("/admin/types/{id}?queued=1")).into_response())
}

pub(crate) async fn defined_permissions(app: &App) -> Result<PermissionRegistry> {
    let site = SiteDefinition::load(&app.content).await?;
    Ok(app.modules.permissions(&site)?)
}

async fn role_props(app: &App) -> Result<Vec<Value>> {
    let roles = Roles::load(&mut *app.db.acquire().await?).await?;
    let roles = roles.iter().map(|role| {
        let granted: Vec<_> = match role.grants() {
            Grants::All => vec![],
            Grants::Only(permissions) => permissions.iter().map(PermissionId::as_str).collect(),
        };
        json!({
            "id": role.id().as_str(),
            "label": role.label(),
            "isAdmin": *role.grants() == Grants::All,
            "isBuiltIn": role.id().is_built_in(),
            "permissions": granted,
        })
    });
    Ok(roles.collect())
}

async fn permission_props(app: &App) -> Result<Value> {
    let site = SiteDefinition::load(&app.content).await?;
    let defined = app.modules.permissions(&site)?;
    // The module that defines each permission, for the groups on the page, in
    // the order of the modules.
    let mut modules: BTreeMap<String, (usize, &str)> = BTreeMap::new();
    for (index, module) in app.modules.iter().enumerate() {
        for permission in module.permissions(&site) {
            modules
                .entry(permission.id.as_str().to_owned())
                .or_insert((index, module.label()));
        }
    }
    let module_of = |id: &str| modules.get(id).copied().unwrap_or((usize::MAX, "Other"));
    let mut defined: Vec<_> = defined.iter().collect();
    // Keeps the permissions of each module, and of each content type, together.
    defined.sort_by_key(|permission| {
        (
            module_of(permission.id.as_str()).0,
            !permission.restricted,
            &permission.title,
        )
    });
    let permissions: Vec<_> = defined
        .into_iter()
        .map(|permission| {
            json!({
                "id": permission.id.as_str(),
                "title": permission.title,
                "restricted": permission.restricted,
                "module": module_of(permission.id.as_str()).1,
            })
        })
        .collect();
    Ok(json!({ "permissions": permissions, "roles": role_props(app).await? }))
}

pub(crate) async fn permissions(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
) -> Result<Response> {
    visitor.require(&ADMINISTER_PERMISSIONS)?;
    Ok(visitor.page("AdminPermissions", permission_props(&app).await?))
}

#[derive(Deserialize)]
pub(crate) struct PermissionChange {
    role: String,
    permission: String,
    granted: bool,
}

/// Changes one permission at a time, so that two people editing permissions do
/// not undo each other's work.
pub(crate) async fn set_permission(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Json(change): Json<PermissionChange>,
) -> Result<Redirect> {
    visitor.require(&ADMINISTER_PERMISSIONS)?;
    let defined = defined_permissions(&app).await?;
    let role = RoleId::new(change.role)?;
    let permission = PermissionId::from(change.permission);
    Roles::update(&app.db, |roles| {
        if change.granted {
            roles.grant(&role, &permission, &defined)
        } else {
            roles.revoke(&role, &permission)
        }
    })
    .await?;
    tracing::info!(
        target: "audit",
        user = visitor.user.as_ref().map(|user| user.name.as_str()),
        role = %role.as_str(),
        permission = %permission,
        granted = change.granted,
        "permission changed"
    );
    Ok(Redirect::to("/admin/permissions"))
}

#[derive(Deserialize)]
pub(crate) struct NewRole {
    id: String,
    label: String,
}

pub(crate) async fn create_role(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Json(form): Json<NewRole>,
) -> Result<Response> {
    visitor.require(&ADMINISTER_PERMISSIONS)?;
    let label = form.label.trim().to_owned();
    let role_id = form.id.clone();
    let result = match RoleId::new(form.id) {
        Ok(_) if label.is_empty() => Err(("label", "Enter a name.".to_owned())),
        Ok(id) => match Roles::update(&app.db, |roles| roles.add(Role::new(id, label))).await {
            Err(error @ AuthError::DuplicateRole(_)) => Err(("id", error.to_string())),
            result => Ok(result?),
        },
        Err(AuthError::InvalidRoleId(_)) => Err((
            "id",
            "Use lowercase letters, digits and underscores.".to_owned(),
        )),
        Err(error) => Err(("id", error.to_string())),
    };
    Ok(match result {
        Ok(()) => {
            tracing::info!(target: "audit", user = actor(&visitor), role = %role_id, "role created");
            Redirect::to("/admin/permissions").into_response()
        }
        Err((field, message)) => visitor.invalid(
            "AdminPermissions",
            permission_props(&app).await?,
            &BTreeMap::from([(field.to_owned(), message)]),
        ),
    })
}

pub(crate) async fn delete_role(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path(id): Path<String>,
) -> Result<Redirect> {
    visitor.require(&ADMINISTER_PERMISSIONS)?;
    let id = RoleId::new(id)?;
    if visitor.account.roles().contains(&id) {
        // Otherwise administrators could lock themselves out.
        return Err(Error::Denied);
    }
    Roles::update(&app.db, |roles| roles.remove(&id)).await?;
    tracing::info!(target: "audit", user = actor(&visitor), role = id.as_str(), "role deleted");
    Ok(Redirect::to("/admin/permissions"))
}

const PEOPLE_PER_PAGE: i64 = 50;
const WAITING_SHOWN: i64 = 50;

#[derive(Deserialize, Default)]
pub(crate) struct PeopleQuery {
    /// Part of a name or an email address.
    #[serde(default)]
    q: String,
    #[serde(default)]
    page: Option<i64>,
}

impl PeopleQuery {
    /// The list as it was, so that a change does not send people back to the
    /// first page of everybody.
    fn url(&self) -> String {
        let mut url = "/admin/people".to_owned();
        let mut separator = '?';
        if !self.q.is_empty() {
            url.push_str(&format!("{separator}q="));
            for byte in self.q.bytes() {
                if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
                    url.push(char::from(byte));
                } else {
                    url.push_str(&format!("%{byte:02X}"));
                }
            }
            separator = '&';
        }
        if let Some(page) = self.page {
            url.push_str(&format!("{separator}page={page}"));
        }
        url
    }
}

async fn people_props(app: &App, visitor: &Visitor, query: &PeopleQuery) -> Result<Value> {
    let page = query.page.unwrap_or(1).max(1);
    let (found, total) = User::find(
        &app.db,
        &query.q,
        (page - 1).saturating_mul(PEOPLE_PER_PAGE),
        PEOPLE_PER_PAGE,
    )
    .await?;
    let person = |user: UserSummary| {
        json!({
            "id": user.id.0,
            "name": user.name,
            "email": user.email,
            "active": user.active,
            "awaitingApproval": user.awaiting_approval,
            "unverified": user.unverified,
            "twoFactor": user.two_factor,
            "roles": user.roles.iter().map(RoleId::as_str).collect::<Vec<_>>(),
            "isSelf": visitor.account.id() == Some(user.id),
        })
    };
    let users: Vec<_> = found.into_iter().map(person).collect();
    // Whatever the page or the search, so that nobody waits unseen.
    let (waiting, waiting_total) = User::waiting(&app.db, WAITING_SHOWN).await?;
    let waiting: Vec<_> = waiting.into_iter().map(person).collect();
    Ok(json!({
        "users": users,
        "waiting": waiting,
        "waitingTotal": waiting_total,
        "total": total,
        "page": page,
        "pages": (total + PEOPLE_PER_PAGE - 1) / PEOPLE_PER_PAGE,
        "search": query.q,
        "roles": role_props(app).await?,
        "canAssignRoles": visitor.permissions.has(&ADMINISTER_PERMISSIONS),
    }))
}

pub(crate) async fn people(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Query(query): Query<PeopleQuery>,
) -> Result<Response> {
    visitor.require(&ADMINISTER_USERS)?;
    Ok(visitor.page("AdminPeople", people_props(&app, &visitor, &query).await?))
}

/// What one person's page shows: their profile fields, read only, for those
/// who may see them, and what deleting the account would do.
async fn person_props(app: &App, visitor: &Visitor, id: UserId) -> Result<Value> {
    let user = User::summary(&app.db, id).await?.ok_or(Error::NotFound)?;
    let mut props = json!({
        "id": user.id.0,
        "name": user.name,
        "email": user.email,
        "isSelf": visitor.account.id() == Some(user.id),
        "owned": app.content.owned_content(id).await?,
        "profile": null,
    });
    if visitor.permissions.has(&VIEW_PROFILES) {
        let settings = app.content.account_settings().await?;
        let (_, stored) = User::profile(&app.db, id).await?;
        let values: Fields = serde_json::from_value(stored).unwrap_or_default();
        let wanted: Vec<_> = referenced_ids(&values).iter().map(|id| id.0).collect();
        let titles = app.content.load_many(&wanted).await?;
        let shown = |value: &FieldValue| match value {
            FieldValue::Text(text) | FieldValue::Date(text) | FieldValue::DateTime(text) => {
                text.clone()
            }
            FieldValue::Html(html) => html.as_str().to_owned(),
            FieldValue::Int(number) => number.to_string(),
            FieldValue::Float(number) => number.to_string(),
            FieldValue::Bool(true) => "Yes".into(),
            FieldValue::Bool(false) => "No".into(),
            FieldValue::Link(link) if link.title.is_empty() => link.url.clone(),
            FieldValue::Link(link) => format!("{} ({})", link.title, link.url),
            FieldValue::Meta(meta) => meta.title.clone(),
            // Content that the administrator cannot view is not named.
            FieldValue::Ref(reference) => titles
                .iter()
                .find(|node| node.id == Some(*reference) && can_view(visitor, node))
                .map_or_else(
                    || "Content you cannot view".to_owned(),
                    |node| node.title.clone(),
                ),
        };
        let fields: Vec<_> = settings
            .fields
            .iter()
            .map(|field| {
                let values: Vec<_> = values
                    .get(&field.name)
                    .into_iter()
                    .flatten()
                    .map(&shown)
                    .collect();
                json!({ "name": field.name, "label": field.label, "values": values })
            })
            .collect();
        props["profile"] = json!({ "fields": fields });
    }
    Ok(props)
}

pub(crate) async fn person(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path(id): Path<i64>,
) -> Result<Response> {
    visitor.require(&ADMINISTER_USERS)?;
    Ok(visitor.page(
        "AdminPerson",
        person_props(&app, &visitor, UserId(id)).await?,
    ))
}

/// What happens to what a person owns when their account is deleted. There is
/// no default: the administrator chooses every time.
#[derive(Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ContentFate {
    /// It stays, with no owner.
    Keep,
    /// The content goes with the account.
    Delete,
}

#[derive(Deserialize)]
pub(crate) struct DeleteUser {
    content: ContentFate,
}

pub(crate) async fn delete_user(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path(id): Path<i64>,
    Json(form): Json<DeleteUser>,
) -> Result<Response> {
    visitor.require(&ADMINISTER_USERS)?;
    let id = UserId(id);
    if visitor.account.id() == Some(id) {
        // People close their own account on their account page, with a password.
        return Err(Error::Denied);
    }
    User::summary(&app.db, id).await?.ok_or(Error::NotFound)?;
    let mut tx = app.db.begin().await?;
    if form.content == ContentFate::Delete {
        app.content
            .delete_owned_content(&mut tx, id, visitor.account.id())
            .await?;
    }
    match User::delete(&mut tx, id).await {
        Ok(()) => {}
        Err(error @ AuthError::LastAdministrator) => {
            let errors = BTreeMap::from([("delete".to_owned(), error.to_string())]);
            return Ok(visitor.invalid(
                "AdminPerson",
                person_props(&app, &visitor, id).await?,
                &errors,
            ));
        }
        Err(error) => return Err(error.into()),
    }
    tx.commit().await?;
    // The ID, not the name: the log outlives the account.
    let content = if form.content == ContentFate::Delete {
        "deleted"
    } else {
        "kept"
    };
    tracing::info!(target: "audit", user = actor(&visitor), affected = id.0, content, "user deleted");
    Ok(Redirect::to("/admin/people").into_response())
}

#[derive(Deserialize)]
pub(crate) struct NewUser {
    name: String,
    #[serde(default)]
    email: String,
    password: String,
}

pub(crate) async fn create_user(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Query(query): Query<PeopleQuery>,
    Json(form): Json<NewUser>,
) -> Result<Response> {
    visitor.require(&ADMINISTER_USERS)?;
    let user = drust_auth::NewUser {
        name: &form.name,
        email: Some(&form.email),
        password: &form.password,
        roles: &[],
        active: true,
        unverified: false,
    };
    let (field, error) = match User::create_with(&app.db, user).await {
        Ok(_) => {
            tracing::info!(target: "audit", user = actor(&visitor), created = %form.name, "user created");
            return Ok(Redirect::to(&query.url()).into_response());
        }
        Err(error @ (AuthError::NameTaken(_) | AuthError::EmptyName | AuthError::InvalidName)) => {
            ("name", error)
        }
        Err(error @ (AuthError::InvalidEmail | AuthError::EmailTaken(_))) => ("email", error),
        Err(error @ AuthError::ShortPassword(_)) => ("password", error),
        Err(error) => return Err(error.into()),
    };
    let errors = BTreeMap::from([(field.to_owned(), error.to_string())]);
    Ok(visitor.invalid(
        "AdminPeople",
        people_props(&app, &visitor, &query).await?,
        &errors,
    ))
}

#[derive(Deserialize)]
pub(crate) struct UserChange {
    active: Option<bool>,
    email: Option<String>,
    roles: Option<Vec<String>>,
}

pub(crate) async fn update_user(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path(id): Path<i64>,
    Query(query): Query<PeopleQuery>,
    Json(change): Json<UserChange>,
) -> Result<Response> {
    visitor.require(&ADMINISTER_USERS)?;
    let id = UserId(id);
    if visitor.account.id() == Some(id) {
        // Otherwise administrators could lock themselves out.
        return Err(Error::Denied);
    }
    if let Some(roles) = change.roles {
        // Assigning a role hands out its permissions.
        visitor.require(&ADMINISTER_PERMISSIONS)?;
        let roles = roles
            .into_iter()
            .map(RoleId::new)
            .collect::<Result<Vec<_>, _>>()?;
        User::set_roles(&app.db, id, &roles).await?;
        tracing::info!(target: "audit", user = actor(&visitor), affected = id.0, "user roles changed");
    }
    if let Some(email) = change.email {
        match User::set_email(&app.db, id, Some(&email)).await {
            Ok(()) => {
                tracing::info!(target: "audit", user = actor(&visitor), affected = id.0, "email address changed by an administrator");
            }
            Err(error @ (AuthError::InvalidEmail | AuthError::EmailTaken(_))) => {
                let errors = BTreeMap::from([("email".to_owned(), error.to_string())]);
                return Ok(visitor.invalid(
                    "AdminPeople",
                    people_props(&app, &visitor, &query).await?,
                    &errors,
                ));
            }
            Err(error) => return Err(error.into()),
        }
    }
    if let Some(active) = change.active {
        User::set_active(&app.db, id, active).await?;
        let what = if active {
            "user approved or unblocked"
        } else {
            "user blocked"
        };
        tracing::info!(target: "audit", user = actor(&visitor), affected = id.0, "{what}");
    }
    Ok(Redirect::to(&query.url()).into_response())
}

async fn settings_props(app: &App) -> Result<Value> {
    let field_types: Vec<_> = PROFILE_FIELD_TYPES
        .iter()
        .filter_map(|id| app.content.field_types.get(id))
        .map(|field_type| json!({ "id": field_type.id(), "label": field_type.label() }))
        .collect();
    Ok(json!({
        "settings": app.content.account_settings().await?,
        "roles": role_props(app).await?,
        "secretKeySet": app.secret_key.is_some(),
        "answers": app.content.profile_answers().await?,
        "fieldTypes": field_types,
        "contentTypes": app.content.types().await?.iter()
            .map(|kind| json!({ "id": kind.id, "label": kind.label }))
            .collect::<Vec<_>>(),
    }))
}

pub(crate) async fn account_settings(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
) -> Result<Response> {
    visitor.require(&ADMINISTER_USERS)?;
    Ok(visitor.page("AdminAccountSettings", settings_props(&app).await?))
}

#[derive(Deserialize)]
pub(crate) struct SettingsChange {
    /// The settings as they were when the form was opened.
    original: AccountSettings,
    changed: AccountSettings,
    /// The saved fields that have answers, which the form said would be deleted.
    #[serde(default)]
    remove: Vec<String>,
}

/// Roles that newly have to use two-factor login must exist, and the site
/// must be able to keep the secrets. Roles that already had to are not asked
/// again, so that a site that lost its key can still turn the rule off.
async fn two_factor_errors(app: &App, change: &SettingsChange) -> Result<BTreeMap<String, String>> {
    let added: Vec<_> = change
        .changed
        .two_factor_roles
        .iter()
        .filter(|role| !change.original.two_factor_roles.contains(role))
        .collect();
    let mut errors = BTreeMap::new();
    if added.is_empty() {
        return Ok(errors);
    }
    let roles = Roles::load(&mut *app.db.acquire().await?).await?;
    let known = |role: &&String| {
        RoleId::new(role.as_str())
            .ok()
            .is_some_and(|id| id != RoleId::anonymous() && roles.get(&id).is_some())
    };
    if added.iter().any(|role| !known(role)) {
        errors.insert(
            "two_factor_roles".to_owned(),
            "Choose roles that exist.".to_owned(),
        );
    } else if app.secret_key.is_none() {
        errors.insert(
            "two_factor_roles".to_owned(),
            "Set SECRET_KEY on the server before requiring two-factor login.".to_owned(),
        );
    }
    Ok(errors)
}

pub(crate) async fn save_account_settings(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Json(change): Json<SettingsChange>,
) -> Result<Response> {
    visitor.require(&ADMINISTER_USERS)?;
    let errors = two_factor_errors(&app, &change).await?;
    if !errors.is_empty() {
        return Ok(visitor.invalid("AdminAccountSettings", settings_props(&app).await?, &errors));
    }
    match app
        .content
        .save_account_settings(&change.original, &change.changed, &change.remove)
        .await
    {
        Ok(()) => Ok(Redirect::to("/admin/people").into_response()),
        Err(EntityError::Invalid(errors)) => {
            Ok(visitor.invalid("AdminAccountSettings", settings_props(&app).await?, &errors))
        }
        Err(error) => Err(error.into()),
    }
}
