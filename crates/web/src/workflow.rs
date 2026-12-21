use std::collections::BTreeMap;

use axum::{
    Extension, Json,
    extract::{Path, State},
    response::{IntoResponse, Redirect, Response},
};
use rustpal_entity::{ADMINISTER_WORKFLOWS, Error as EntityError, Workflow};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{App, Error, Result, admin::actor, visitor::Visitor};

/// What a state is called when there is no workflow to say.
pub(crate) fn plain_label(state: &rustpal_entity::State) -> String {
    let name = state.as_str().replace('_', " ");
    let mut chars = name.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

const LIST: &str = "/admin/workflows";

/// Workflows decide who can publish, so changes to them are kept in the log.
fn audit(visitor: &Visitor, what: &str, workflow: &str) {
    tracing::info!(target: "audit", user = actor(visitor), workflow = workflow, "{what}");
}

async fn list_props(app: &App) -> Result<Value> {
    let types = app.content.types().await?;
    let workflows: Vec<_> = app
        .content
        .workflows()
        .await?
        .into_iter()
        .map(|workflow| {
            let used_by: Vec<_> = types
                .iter()
                .filter(|kind| kind.workflow.as_deref() == Some(workflow.id.as_str()))
                .map(|kind| kind.label.clone())
                .collect();
            json!({ "workflow": workflow, "usedBy": used_by })
        })
        .collect();
    Ok(json!({ "workflows": workflows }))
}

pub(crate) async fn list(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
) -> Result<Response> {
    visitor.require(&ADMINISTER_WORKFLOWS)?;
    Ok(visitor.page("AdminWorkflows", list_props(&app).await?))
}

pub(crate) async fn create(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Json(workflow): Json<Workflow>,
) -> Result<Response> {
    visitor.require(&ADMINISTER_WORKFLOWS)?;
    match app.content.create_workflow(&workflow).await {
        Ok(()) => {
            audit(&visitor, "workflow created", &workflow.id);
            Ok(Redirect::to(LIST).into_response())
        }
        Err(EntityError::Invalid(errors)) => {
            Ok(visitor.invalid("AdminWorkflows", list_props(&app).await?, &errors))
        }
        Err(error) => Err(error.into()),
    }
}

async fn edit_props(app: &App, id: &str) -> Result<Value> {
    let workflow = app.content.workflow(id).await?.ok_or(Error::NotFound)?;
    Ok(json!({ "workflow": workflow }))
}

pub(crate) async fn edit(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path(id): Path<String>,
) -> Result<Response> {
    visitor.require(&ADMINISTER_WORKFLOWS)?;
    Ok(visitor.page("AdminWorkflow", edit_props(&app, &id).await?))
}

#[derive(Deserialize)]
pub(crate) struct Change {
    /// The workflow as it was when the form was opened.
    original: Workflow,
    changed: Workflow,
}

pub(crate) async fn update(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path(id): Path<String>,
    Json(change): Json<Change>,
) -> Result<Response> {
    visitor.require(&ADMINISTER_WORKFLOWS)?;
    if change.original.id != id {
        return Err(Error::NotFound);
    }
    let errors = match app
        .content
        .update_workflow(&change.original, &change.changed)
        .await
    {
        Ok(()) => {
            audit(&visitor, "workflow changed", &id);
            return Ok(Redirect::to(LIST).into_response());
        }
        Err(EntityError::Invalid(errors)) => errors,
        Err(EntityError::Conflict) => {
            let message = "Someone else has changed this workflow since you opened it.";
            BTreeMap::from([("form".to_owned(), message.to_owned())])
        }
        Err(error) => return Err(error.into()),
    };
    Ok(visitor.invalid("AdminWorkflow", edit_props(&app, &id).await?, &errors))
}

pub(crate) async fn delete(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path(id): Path<String>,
) -> Result<Response> {
    visitor.require(&ADMINISTER_WORKFLOWS)?;
    app.content.workflow(&id).await?.ok_or(Error::NotFound)?;
    match app.content.delete_workflow(&id).await {
        Ok(()) => {
            audit(&visitor, "workflow deleted", &id);
            Ok(Redirect::to(LIST).into_response())
        }
        Err(EntityError::Invalid(errors)) => {
            let errors = errors
                .into_values()
                .map(|message| (format!("{id}.form"), message))
                .collect();
            let visitor = Visitor {
                url: LIST.to_owned(),
                ..visitor
            };
            Ok(visitor.invalid("AdminWorkflows", list_props(&app).await?, &errors))
        }
        Err(error) => Err(error.into()),
    }
}
