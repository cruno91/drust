//! Scheduling, links to drafts, previews and the comparison of versions.

use std::{collections::HashMap, sync::Arc, time::Duration};

use async_trait::async_trait;
use axum::{
    Extension, Form, Json,
    extract::{Path, Query, State},
    http::{HeaderValue, header},
    response::{IntoResponse, Redirect, Response},
};
use rustpal_core::EntityId;
use rustpal_entity::{
    Content, Error as EntityError, Node, Operation, PreviewKind, ScheduleState, compare,
    preview_address, referenced_ids,
};
use rustpal_system::{Result as TaskResult, ScheduledTask};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    App, Error, Result,
    node::{self, NodeForm},
    visitor::Visitor,
};

/// How often scheduled changes are looked for. A change happens within about
/// this long after its time.
const EVERY: Duration = Duration::from_secs(30);
/// Most changes made in one run, so that a crowd of them does not hold up the rest.
const PER_RUN: i64 = 50;

/// Hands an error to the task runner, which records it on the status page.
fn failed(error: EntityError) -> rustpal_system::Error {
    match error {
        EntityError::Database(error) => error.into(),
        other => rustpal_core::Error::Listener(Box::new(other)).into(),
    }
}

/// Makes the changes that are due.
pub(crate) struct RunSchedules(pub Arc<Content>);

#[async_trait]
impl ScheduledTask for RunSchedules {
    fn name(&self) -> &str {
        "publish scheduled content"
    }

    fn every(&self) -> Duration {
        EVERY
    }

    async fn run(&self) -> TaskResult<()> {
        let runs = self.0.run_due_schedules(PER_RUN).await.map_err(failed)?;
        for run in runs {
            let who = run.by.as_deref().unwrap_or("an account that is gone");
            match &run.result {
                Ok(()) => tracing::info!(
                    target: "audit", user = who, node = run.node, change = run.transition.as_str(),
                    "scheduled change made"
                ),
                Err(reason) => tracing::warn!(
                    user = who,
                    node = run.node,
                    change = run.transition.as_str(),
                    reason,
                    "scheduled change could not be made"
                ),
            }
        }
        Ok(())
    }
}

/// Forgets finished schedules and links that stopped working.
pub(crate) struct CleanUp(pub Arc<Content>);

#[async_trait]
impl ScheduledTask for CleanUp {
    fn name(&self) -> &str {
        "delete old schedules and preview links"
    }

    fn every(&self) -> Duration {
        Duration::from_secs(60 * 60 * 24)
    }

    async fn run(&self) -> TaskResult<()> {
        self.0.clean_schedules().await.map_err(failed)?;
        self.0.clean_preview_links().await.map_err(failed)?;
        Ok(())
    }
}

/// Tells search engines and caches to leave a page alone, and keeps its
/// address from being passed on to other sites.
pub(crate) fn private(mut response: Response) -> Response {
    let headers = response.headers_mut();
    headers.insert(
        "x-robots-tag",
        HeaderValue::from_static("noindex, nofollow"),
    );
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    response
}

/// What the page for scheduling and links needs.
async fn props(
    app: &App,
    visitor: &Visitor,
    node: &Node,
    new_link: Option<String>,
) -> Result<Value> {
    let content_type = app.content.content_type(&node.content_type).await?;
    let workflow = app.content.workflow_of(&content_type).await?;
    // The version a change is made for is the newest one.
    let latest = app.content.latest(node.clone()).await?;
    let changes: Vec<Value> = match &workflow {
        Some(workflow) => workflow
            .usable(std::slice::from_ref(&latest.state), &visitor.permissions)
            .map(|transition| json!({ "id": transition.id, "label": transition.label }))
            .collect(),
        None => vec![
            json!({ "id": "published", "label": "Publish" }),
            json!({ "id": "draft", "label": "Unpublish" }),
        ],
    };
    let schedules: Vec<Value> = app
        .content
        .schedules(node)
        .await?
        .into_iter()
        .map(|schedule| {
            json!({
                "id": schedule.id,
                "label": schedule.label,
                "runAt": schedule.run_at,
                "by": schedule.by,
                "state": schedule.state.as_str(),
                "outcome": schedule.outcome,
                "waiting": schedule.state == ScheduleState::Waiting,
            })
        })
        .collect();
    let links: Vec<Value> = app
        .content
        .preview_links(node)
        .await?
        .into_iter()
        .map(|link| {
            json!({
                "id": link.id, "by": link.by, "created": link.created,
                "expires": link.expires, "headless": link.headless
            })
        })
        .collect();
    Ok(json!({
        "node": node::summary(node),
        "revision": latest.revision,
        "revisionTitle": latest.title,
        "changes": changes,
        "schedules": schedules,
        "links": links,
        "newLink": new_link,
        "canOpenPreview": content_type.preview_url.is_some(),
    }))
}

pub(crate) async fn page(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path(id): Path<i64>,
) -> Result<Response> {
    let node = node::load_for(&app, &visitor, id, Operation::Update).await?;
    let props = props(&app, &visitor, &node, None).await?;
    Ok(visitor.page("NodeSchedule", props))
}

async fn again(app: &App, visitor: &Visitor, node: &Node, error: EntityError) -> Result<Response> {
    match error {
        EntityError::Invalid(errors) => {
            let props = props(app, visitor, node, None).await?;
            Ok(visitor.invalid("NodeSchedule", props, &errors))
        }
        other => Err(other.into()),
    }
}

#[derive(Deserialize)]
pub(crate) struct ScheduleForm {
    revision: i64,
    transition: String,
    /// Unix time, worked out by the browser from the time the editor chose.
    #[serde(rename = "runAt")]
    run_at: i64,
}

pub(crate) async fn schedule(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path(id): Path<i64>,
    Json(form): Json<ScheduleForm>,
) -> Result<Response> {
    let node = node::load_for(&app, &visitor, id, Operation::Update).await?;
    let made = app
        .content
        .schedule(
            &node,
            form.revision,
            &form.transition,
            form.run_at,
            &visitor.account,
            &visitor.permissions,
        )
        .await;
    match made {
        Ok(_) => {
            tracing::info!(target: "audit", user = crate::admin::actor(&visitor), node = id, change = form.transition.as_str(), "change scheduled");
            Ok(Redirect::to(&format!("/node/{id}/schedule")).into_response())
        }
        Err(error) => again(&app, &visitor, &node, error).await,
    }
}

pub(crate) async fn cancel(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path((id, schedule)): Path<(i64, i64)>,
) -> Result<Redirect> {
    let node = node::load_for(&app, &visitor, id, Operation::Update).await?;
    app.content
        .unschedule(&node, schedule, &visitor.account, &visitor.permissions)
        .await?;
    tracing::info!(target: "audit", user = crate::admin::actor(&visitor), node = id, "scheduled change cancelled");
    Ok(Redirect::to(&format!("/node/{id}/schedule")))
}

#[derive(Deserialize)]
pub(crate) struct LinkForm {
    days: i64,
}

pub(crate) async fn create_link(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path(id): Path<i64>,
    Json(form): Json<LinkForm>,
) -> Result<Response> {
    let node = node::load_for(&app, &visitor, id, Operation::Update).await?;
    let made = app
        .content
        .create_preview_link(
            &node,
            form.days.saturating_mul(24),
            PreviewKind::Share,
            &visitor.account,
            &visitor.permissions,
        )
        .await;
    match made {
        Ok(token) => {
            // Shown once: only a hash of it is kept.
            let link = app.link(&format!("/preview/{token}"));
            let props = props(&app, &visitor, &node, Some(link)).await?;
            Ok(private(visitor.page("NodeSchedule", props)))
        }
        Err(error) => again(&app, &visitor, &node, error).await,
    }
}

/// Makes a link that works for an hour and sends the editor to the preview
/// address of the content type, on the separate frontend.
pub(crate) async fn open_preview(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path(id): Path<i64>,
) -> Result<Response> {
    let node = node::load_for(&app, &visitor, id, Operation::Update).await?;
    let content_type = app.content.content_type(&node.content_type).await?;
    let Some(template) = content_type.preview_url.as_deref() else {
        return Err(Error::NotFound);
    };
    let token = app
        .content
        .create_preview_link(
            &node,
            1,
            PreviewKind::Headless,
            &visitor.account,
            &visitor.permissions,
        )
        .await?;
    let address = preview_address(template, &token, &node.url());
    Ok(private(Redirect::to(&address).into_response()))
}

pub(crate) async fn revoke_link(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path((id, link)): Path<(i64, i64)>,
) -> Result<Redirect> {
    let node = node::load_for(&app, &visitor, id, Operation::Update).await?;
    app.content
        .revoke_preview_link(&node, link, &visitor.account, &visitor.permissions)
        .await?;
    Ok(Redirect::to(&format!("/node/{id}/schedule")))
}

/// What a preview shows: the node, as visitors who may not edit it see it.
async fn preview_page(
    app: &App,
    visitor: &Visitor,
    mut node: Node,
    notice: &str,
    problems: Vec<String>,
) -> Result<Response> {
    let content_type = app.content.content_type(&node.content_type).await?;
    let (fields, _) = node::field_props(app, visitor, &content_type, &mut node).await?;
    let visitor = Visitor {
        content_type: Some(content_type.id),
        ..visitor.clone()
    };
    let props = json!({
        "node": node::summary(&node),
        "fields": fields,
        "canEdit": false,
        "canDelete": false,
        "canViewHistory": false,
        "moderation": Value::Null,
        "preview": { "notice": notice, "problems": problems },
    });
    Ok(private(visitor.page("Node", props)))
}

/// The newest version of a node, for whoever has its link. Links that do not
/// work all look the same.
pub(crate) async fn shared(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path(token): Path<String>,
) -> Result<Response> {
    let Some(node) = app.content.preview(&token).await? else {
        return Err(Error::NotFound);
    };
    preview_page(
        &app,
        &visitor,
        node,
        "This is a preview of a version that is not published. Do not share this address.",
        vec![],
    )
    .await
}

#[derive(Deserialize)]
pub(crate) struct Unsaved {
    /// The form, as JSON: a page cannot send JSON from a plain form.
    data: String,
}

async fn unsaved(app: &App, visitor: &Visitor, mut node: Node, form: &Unsaved) -> Result<Response> {
    let Ok(form) = serde_json::from_str::<NodeForm>(&form.data) else {
        return Err(Error::NotJson);
    };
    form.apply(&mut node);
    let content_type = app.content.content_type(&node.content_type).await?;
    let mut problems = Vec::new();
    match app.content.check_unsaved(&node).await {
        Ok(()) => {}
        Err(EntityError::Invalid(errors)) => problems.extend(errors.into_values()),
        Err(error) => return Err(error.into()),
    }
    app.content.fit(&content_type, &mut node.fields).await?;
    preview_page(
        app,
        visitor,
        node,
        "This is a preview. Nothing has been saved.",
        problems,
    )
    .await
}

pub(crate) async fn preview_new(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path(type_id): Path<String>,
    Form(form): Form<Unsaved>,
) -> Result<Response> {
    node::creatable(&app, &visitor, &type_id).await?;
    let node = Node::new(type_id, visitor.account.id());
    unsaved(&app, &visitor, node, &form).await
}

pub(crate) async fn preview_edit(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path(id): Path<i64>,
    Form(form): Form<Unsaved>,
) -> Result<Response> {
    let (_, node) = node::load_version(&app, &visitor, id, Operation::Update).await?;
    unsaved(&app, &visitor, node, &form).await
}

#[derive(Deserialize)]
pub(crate) struct Versions {
    from: Option<i64>,
    to: Option<i64>,
}

pub(crate) async fn versions(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path(id): Path<i64>,
    Query(chosen): Query<Versions>,
) -> Result<Response> {
    let node = node::load_for(&app, &visitor, id, Operation::ViewHistory).await?;
    let content_type = app.content.content_type(&node.content_type).await?;
    let workflow = app.content.workflow_of(&content_type).await?;
    let all: Vec<_> = app
        .content
        .history(&node)
        .await?
        .into_iter()
        .filter(|revision| node::can_view_in(&visitor, &revision.node, workflow.as_ref()))
        .collect();
    // Without a choice: the newest version, and the one before it.
    let to = chosen.to.or(all.first().map(|revision| revision.id));
    let from = chosen.from.or(all.get(1).map(|revision| revision.id));
    let (Some(from), Some(to)) = (from, to) else {
        return Err(Error::NotFound);
    };
    let before = node::load_revision(&app, &visitor, &node, from).await?;
    let after = node::load_revision(&app, &visitor, &node, to).await?;
    // Names for what the values refer to, for those who may see them.
    let ids: Vec<_> = [&before.node, &after.node]
        .into_iter()
        .flat_map(|node| referenced_ids(&node.fields))
        .collect();
    let mut names: HashMap<i64, String> = HashMap::new();
    for item in app.media.by_ids(&ids).await? {
        names.insert(item.id.0, item.name);
    }
    for term in app
        .content
        .terms_by_id(&ids.iter().map(|id| id.0).collect::<Vec<_>>())
        .await?
    {
        names.insert(term.id.0, term.name);
    }
    let wanted: Vec<_> = ids.iter().map(|id| id.0).collect();
    for other in app.content.load_many(&wanted).await? {
        if let (Some(EntityId(id)), true) = (other.id, node::can_view(&visitor, &other)) {
            names.insert(id, other.title);
        }
    }
    let name_of = |id: i64| {
        names
            .get(&id)
            .cloned()
            .unwrap_or_else(|| "Something that is hidden or gone".to_owned())
    };
    let diffs = compare(&content_type, &before.node, &after.node, &name_of);
    let props = json!({
        "node": node::summary(&node),
        "from": node::revision_props(&before, &node, workflow.as_ref()),
        "to": node::revision_props(&after, &node, workflow.as_ref()),
        "diffs": diffs,
    });
    Ok(visitor.page("Compare", props))
}
