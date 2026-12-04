use std::collections::BTreeMap;

use axum::{
    Extension, Json,
    extract::{Path, Query, State},
    response::{IntoResponse, Redirect, Response},
};
use rustpal_core::EntityId;
use rustpal_entity::{Error as EntityError, Operation};
use rustpal_layout::{ADMINISTER_MENUS, LinkTarget, Menu};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{App, Error, Result, views::term_options, visitor::Visitor};

#[derive(Deserialize)]
pub(crate) struct Search {
    text: String,
}

/// Content to link to.
pub(crate) async fn search_content(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Query(search): Query<Search>,
) -> Result<Json<Value>> {
    if visitor.user.is_none() {
        return Err(Error::Denied);
    }
    let nodes = app.content.search(&search.text, 20).await?;
    let visible = nodes.iter().filter(|node| {
        node.access(Operation::View, &visitor.account, &visitor.permissions)
            .is_allowed()
    });
    let items: Vec<_> = visible
        .map(|node| json!({ "id": node.id, "title": node.title }))
        .collect();
    Ok(Json(json!(items)))
}

/// Everything that links can lead to, and the titles of the content that
/// `links` lead to now.
async fn link_options(app: &App, links: &[&LinkTarget]) -> Result<Value> {
    let ids: Vec<_> = links
        .iter()
        .filter_map(|link| match link {
            LinkTarget::Node(EntityId(id)) => Some(*id),
            _ => None,
        })
        .collect();
    let nodes = app.content.load_many(&ids).await?;
    let nodes: Vec<_> = nodes
        .iter()
        .map(|node| json!({ "id": node.id, "title": node.title }))
        .collect();
    let views = app.views.list().await?;
    let views: Vec<_> = views
        .iter()
        .map(|view| json!({ "id": view.id, "name": view.label }))
        .collect();
    Ok(json!({ "nodes": nodes, "terms": term_options(app).await?, "views": views }))
}

pub(crate) async fn menus(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
) -> Result<Response> {
    visitor.require(&ADMINISTER_MENUS)?;
    Ok(visitor.page("AdminMenus", json!({ "menus": app.layout.menus().await? })))
}

async fn menu_props(app: &App, menu: &Menu) -> Result<Value> {
    Ok(json!({ "menu": menu, "options": link_options(app, &menu.targets()).await? }))
}

pub(crate) async fn menu(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path(id): Path<String>,
) -> Result<Response> {
    visitor.require(&ADMINISTER_MENUS)?;
    let menu = app.layout.menu(&id).await?;
    Ok(visitor.page("AdminMenu", menu_props(&app, &menu).await?))
}

#[derive(Deserialize)]
pub(crate) struct Change<T> {
    /// What was edited, unless it is new.
    original: Option<T>,
    changed: T,
}

pub(crate) async fn save_menu(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Json(Change { original, changed }): Json<Change<Menu>>,
) -> Result<Response> {
    visitor.require(&ADMINISTER_MENUS)?;
    let errors = match app.layout.save_menu(original.as_ref(), &changed).await {
        Ok(()) if original.is_some() => return Ok(Redirect::to("/admin/menus").into_response()),
        Ok(()) => {
            return Ok(Redirect::to(&format!("/admin/menus/{}", changed.id)).into_response());
        }
        Err(EntityError::Invalid(errors)) => errors,
        Err(EntityError::Conflict) => conflict("menu"),
        Err(error) => return Err(error.into()),
    };
    match original {
        Some(menu) => {
            let visitor = Visitor {
                url: format!("/admin/menus/{}", menu.id),
                ..visitor
            };
            Ok(visitor.invalid("AdminMenu", menu_props(&app, &menu).await?, &errors))
        }
        None => {
            let props = json!({ "menus": app.layout.menus().await? });
            Ok(visitor.invalid("AdminMenus", props, &errors))
        }
    }
}

fn conflict(what: &str) -> BTreeMap<String, String> {
    let message = format!("Someone else has changed this {what} since you opened it.");
    BTreeMap::from([("form".to_owned(), message)])
}

pub(crate) async fn delete_menu(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path(id): Path<String>,
) -> Result<Redirect> {
    visitor.require(&ADMINISTER_MENUS)?;
    app.layout.delete_menu(&id).await?;
    Ok(Redirect::to("/admin/menus"))
}
