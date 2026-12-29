use std::collections::BTreeMap;

use axum::{
    Extension, Json,
    extract::{Path, Query, State},
    http::{StatusCode, Uri},
    response::{IntoResponse, Redirect, Response},
};
use rustpal_core::{Access, CacheMetadata, Renderable};
use rustpal_entity::{Error as EntityError, NODE_LIST_TAG};
use rustpal_views::{ADMINISTER_VIEWS, Control, Display, Results, Table, View, Viewer};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    App, Error, Result, admin::defined_permissions, middleware::QueryNames, node::summary,
    visitor::Visitor,
};

struct ViewPage {
    view: View,
    headings: Vec<String>,
    results: Results,
    table: Table,
    path: String,
    access: Access,
    /// The filters that visitors choose, with what they chose.
    controls: Vec<Control>,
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
            "display": self.view.display,
            "headings": self.headings,
            "rows": self.table.rows,
            "grouped": self.view.group_by.is_some(),
            "controls": self.controls,
        }))
    }
    fn cache_metadata(&self) -> CacheMetadata {
        let cache = self.access.cache.clone().merge(self.table.cache.clone());
        cache.with_tag(NODE_LIST_TAG)
    }
}

/// Shows the page of the view that the address asks for.
pub(crate) async fn show(app: &App, visitor: &Visitor, view: View, uri: &Uri) -> Result<Response> {
    let access = view.access(&visitor.permissions);
    if !access.is_allowed() {
        return Err(Error::Denied);
    }
    let query = Query::<BTreeMap<String, String>>::try_from_uri(uri)
        .map(|Query(query)| query)
        .unwrap_or_default();
    // A page that is not a number does not exist, like page 0 and the pages
    // after the last.
    let page = match query.get("page") {
        Some(page) => page.parse().map_err(|_| Error::NotFound)?,
        None => 1,
    };
    let exposed = app.views.exposed(&view, &query).await?;
    let results = app.views.run(&exposed.view, page).await?;
    let table = rows(app, visitor, &view, &results).await?;
    let headings = view.headings(&app.content.types().await?);
    let shown = ViewPage {
        view,
        headings,
        results,
        table,
        path: uri.path().to_owned(),
        access,
        controls: exposed.controls,
    };
    // Every search is a page of its own, and none is worth keeping.
    if exposed.keywords {
        return Ok(visitor.page(shown.component(), shown.props()?));
    }
    // The values the page reads, so that others do not make copies of it.
    let mut names = vec!["page".to_owned()];
    for control in &shown.controls {
        if control.input == "range" {
            names.push(format!("{}_from", control.key));
            names.push(format!("{}_to", control.key));
        } else {
            names.push(control.key.clone());
        }
    }
    let mut response = visitor.show(&shown)?;
    response.extensions_mut().insert(QueryNames(names));
    Ok(response)
}

async fn rows(app: &App, visitor: &Visitor, view: &View, results: &Results) -> Result<Table> {
    let viewer = Viewer {
        account: &visitor.account,
        permissions: &visitor.permissions,
    };
    let table = app
        .views
        .rows(view, &results.nodes, &viewer, &app.media)
        .await?;
    Ok(table)
}

pub(crate) async fn list(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
) -> Result<Response> {
    visitor.require(&ADMINISTER_VIEWS)?;
    Ok(visitor.page("AdminViews", json!({ "views": app.views.list().await? })))
}

/// Every term, for choosing one.
pub(crate) async fn term_options(app: &App) -> Result<Vec<Value>> {
    let mut terms = Vec::new();
    for vocabulary in app.content.vocabularies().await? {
        for term in app.content.terms(&vocabulary.id).await? {
            let name = format!("{}: {}", vocabulary.label, term.name);
            terms.push(json!({ "id": term.id, "name": name }));
        }
    }
    Ok(terms)
}

async fn form_props(app: &App, view: Option<&View>) -> Result<Value> {
    let terms = term_options(app).await?;
    let permissions = defined_permissions(app).await?;
    let permissions: Vec<_> = permissions
        .iter()
        .map(|permission| json!({ "id": permission.id.as_str(), "title": permission.title }))
        .collect();
    Ok(json!({
        "view": view,
        "types": app.content.types().await?,
        "terms": terms,
        "vocabularies": app.content.vocabularies().await?,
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
    let shown = &results.nodes[..results.nodes.len().min(10)];
    let table = match view.display {
        Display::Teasers => Table::default(),
        _ => {
            let viewer = Viewer {
                account: &visitor.account,
                permissions: &visitor.permissions,
            };
            app.views.rows(&view, shown, &viewer, &app.media).await?
        }
    };
    let nodes: Vec<_> = shown.iter().map(summary).collect();
    let headings = view.headings(&app.content.types().await?);
    let body =
        json!({ "nodes": nodes, "rows": table.rows, "headings": headings, "total": results.total });
    Ok(Json(body).into_response())
}
