use std::collections::BTreeMap;

use axum::{
    Extension, Json,
    extract::{Path, State},
    http::{StatusCode, Uri},
    response::{IntoResponse, Redirect, Response},
};
use rustpal_auth::PermissionId;
use rustpal_core::{Access, CacheMetadata, Renderable};
use rustpal_entity::{ACCESS_CONTENT, Error as EntityError, NODE_LIST_TAG};
use rustpal_views::{ADMINISTER_VIEWS, Results, View};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{App, Error, Result, admin::defined_permissions, node::summary, visitor::Visitor};

struct ViewPage {
    view: View,
    results: Results,
    path: String,
    access: Access,
}

impl Renderable for ViewPage {
    fn component(&self) -> &str {
        "View"
    }
    fn props(&self) -> rustpal_core::Result<Value> {
        Ok(json!({
            "label": self.view.label,
            "nodes": self.results.nodes.iter().map(summary).collect::<Vec<_>>(),
            "page": self.results.page,
            "pages": self.results.pages,
            "path": self.path,
        }))
    }
    fn cache_metadata(&self) -> CacheMetadata {
        let mut cache = self.access.cache.clone().with_tag(NODE_LIST_TAG);
        cache.tags.extend(self.view.cache_tags());
        cache
    }
}

/// Shows the page of the view that the address asks for.
pub(crate) async fn show(app: &App, visitor: &Visitor, view: View, uri: &Uri) -> Result<Response> {
    let mut access = visitor.permissions.check(&ACCESS_CONTENT);
    if let Some(permission) = &view.permission {
        let permission = PermissionId::from(permission.clone());
        access = access.and(visitor.permissions.check(&permission));
    }
    if !access.is_allowed() {
        return Err(Error::Denied);
    }
    let page = uri
        .query()
        .and_then(|query| query.split('&').find_map(|part| part.strip_prefix("page=")))
        .and_then(|page| page.parse().ok())
        .unwrap_or(1);
    let results = app.views.run(&view, page).await?;
    visitor.show(&ViewPage {
        view,
        results,
        path: uri.path().to_owned(),
        access,
    })
}

pub(crate) async fn list(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
) -> Result<Response> {
    visitor.require(&ADMINISTER_VIEWS)?;
    Ok(visitor.page("AdminViews", json!({ "views": app.views.list().await? })))
}

async fn form_props(app: &App, view: Option<&View>) -> Result<Value> {
    let mut terms = Vec::new();
    for vocabulary in app.content.vocabularies().await? {
        for term in app.content.terms(&vocabulary.id).await? {
            let name = format!("{}: {}", vocabulary.label, term.name);
            terms.push(json!({ "id": term.id, "name": name }));
        }
    }
    let permissions = defined_permissions(app).await?;
    let permissions: Vec<_> = permissions
        .iter()
        .map(|permission| json!({ "id": permission.id.as_str(), "title": permission.title }))
        .collect();
    Ok(json!({
        "view": view,
        "types": app.content.types().await?,
        "terms": terms,
        "permissions": permissions,
    }))
}

pub(crate) async fn new(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
) -> Result<Response> {
    visitor.require(&ADMINISTER_VIEWS)?;
    Ok(visitor.page("AdminView", form_props(&app, None).await?))
}

pub(crate) async fn edit(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path(id): Path<String>,
) -> Result<Response> {
    visitor.require(&ADMINISTER_VIEWS)?;
    let view = app.views.get(&id).await?;
    Ok(visitor.page("AdminView", form_props(&app, Some(&view)).await?))
}

#[derive(Deserialize)]
pub(crate) struct ViewChange {
    /// The view as it was when the form was opened, unless it is new.
    original: Option<View>,
    changed: View,
}

pub(crate) async fn save(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Json(ViewChange { original, changed }): Json<ViewChange>,
) -> Result<Response> {
    visitor.require(&ADMINISTER_VIEWS)?;
    let permissions = defined_permissions(&app).await?;
    let errors = match app
        .views
        .save(original.as_ref(), &changed, &permissions)
        .await
    {
        Ok(()) => return Ok(Redirect::to("/admin/views").into_response()),
        Err(EntityError::Invalid(errors)) => errors,
        Err(EntityError::Conflict) => {
            let message = "Someone else has changed this view since you opened it.";
            BTreeMap::from([("form".to_owned(), message.to_owned())])
        }
        Err(error) => return Err(error.into()),
    };
    let url = match &original {
        Some(view) => format!("/admin/views/{}", view.id),
        None => "/admin/add-view".to_owned(),
    };
    let visitor = Visitor { url, ..visitor };
    Ok(visitor.invalid(
        "AdminView",
        form_props(&app, original.as_ref()).await?,
        &errors,
    ))
}

pub(crate) async fn delete(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path(id): Path<String>,
) -> Result<Redirect> {
    visitor.require(&ADMINISTER_VIEWS)?;
    app.views.delete(&id).await?;
    Ok(Redirect::to("/admin/views"))
}

/// The first results of a view that is still being edited.
pub(crate) async fn preview(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Json(view): Json<View>,
) -> Result<Response> {
    visitor.require(&ADMINISTER_VIEWS)?;
    match app.views.check_query(&view).await {
        Ok(()) => {}
        Err(EntityError::Invalid(errors)) => {
            let body = Json(json!({ "errors": errors }));
            return Ok((StatusCode::UNPROCESSABLE_ENTITY, body).into_response());
        }
        Err(error) => return Err(error.into()),
    }
    let results = app.views.run(&view, 1).await?;
    let nodes: Vec<_> = results.nodes.iter().take(10).map(summary).collect();
    Ok(Json(json!({ "nodes": nodes, "total": results.total })).into_response())
}
