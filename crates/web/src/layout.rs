use std::collections::BTreeMap;

use axum::{
    Extension, Json,
    extract::{Path, Query, State},
    response::{IntoResponse, Redirect, Response},
};
use rustpal_auth::Roles;
use rustpal_core::EntityId;
use rustpal_entity::{Error as EntityError, Operation};
use rustpal_layout::{
    ADMINISTER_BLOCKS, ADMINISTER_MENUS, ADMINISTER_SITE, Block, LinkTarget, Menu, Site,
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{App, Error, Result, media, views::term_options, visitor::Visitor};

#[derive(Deserialize)]
pub(crate) struct Search {
    text: String,
    /// Content types to look in, separated by commas. Without it, all of them.
    #[serde(default)]
    types: String,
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
    let types: Vec<_> = search
        .types
        .split(',')
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
        .collect();
    let nodes = app.content.search(&search.text, &types, 20).await?;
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
        Err(EntityError::Conflict) => conflict("this menu"),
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
    let message = format!("Someone else has changed {what} since you opened it.");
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

async fn block_props(app: &App) -> Result<Value> {
    let blocks = app.layout.blocks().await?;
    let images: Vec<_> = blocks.iter().flat_map(Block::images).collect();
    let media = app.media.by_ids(&images).await?;
    let roles = Roles::load(&mut *app.db.acquire().await?).await?;
    let option = |id: &str, name: &str| json!({ "id": id, "name": name });
    let block_types = app.layout.block_types.iter();
    let menus = app.layout.menus().await?;
    let views = app.views.list().await?;
    let types = app.content.types().await?;
    Ok(json!({
        // `blocks` are the ones around the page that is being shown.
        "placed": blocks,
        "media": media.iter().map(media::props).collect::<Vec<_>>(),
        "options": {
            "blockTypes": block_types.map(|kind| option(kind.id(), kind.label())).collect::<Vec<_>>(),
            "menus": menus.iter().map(|menu| option(&menu.id, &menu.label)).collect::<Vec<_>>(),
            "views": views.iter().map(|view| option(&view.id, &view.label)).collect::<Vec<_>>(),
            "contentTypes": types.iter().map(|kind| option(&kind.id, &kind.label)).collect::<Vec<_>>(),
            "roles": roles.iter().map(|role| option(role.id().as_str(), role.label())).collect::<Vec<_>>(),
        },
    }))
}

pub(crate) async fn blocks(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
) -> Result<Response> {
    visitor.require(&ADMINISTER_BLOCKS)?;
    Ok(visitor.page("AdminBlocks", block_props(&app).await?))
}

/// Content types and roles in the visibility of blocks that the site does not
/// have, by form field.
async fn unknown_visibility(app: &App, blocks: &[Block]) -> Result<BTreeMap<String, String>> {
    let types = app.content.types().await?;
    let roles = Roles::load(&mut *app.db.acquire().await?).await?;
    let mut errors = BTreeMap::new();
    for (index, block) in blocks.iter().enumerate() {
        let wrong_type = block
            .show
            .content_types
            .iter()
            .any(|id| !types.iter().any(|kind| kind.id == *id));
        if wrong_type {
            let message = "Choose content types that exist.".to_owned();
            errors.insert(format!("blocks.{index}.content_types"), message);
        }
        let wrong_role = block
            .show
            .roles
            .iter()
            .any(|id| !roles.iter().any(|role| role.id().as_str() == id));
        if wrong_role {
            errors.insert(
                format!("blocks.{index}.roles"),
                "Choose roles that exist.".to_owned(),
            );
        }
    }
    Ok(errors)
}

pub(crate) async fn save_blocks(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Json(Change { original, changed }): Json<Change<Vec<Block>>>,
) -> Result<Response> {
    visitor.require(&ADMINISTER_BLOCKS)?;
    let unknown = unknown_visibility(&app, &changed).await?;
    if !unknown.is_empty() {
        return Ok(visitor.invalid("AdminBlocks", block_props(&app).await?, &unknown));
    }
    let errors = match app
        .layout
        .save_blocks(&original.unwrap_or_default(), changed)
        .await
    {
        Ok(()) => return Ok(Redirect::to("/admin/blocks").into_response()),
        Err(EntityError::Invalid(errors)) => errors,
        Err(EntityError::Conflict) => conflict("the layout"),
        Err(error) => return Err(error.into()),
    };
    Ok(visitor.invalid("AdminBlocks", block_props(&app).await?, &errors))
}

async fn site_props(app: &App) -> Result<Value> {
    let site = app.layout.site().await?;
    let links: Vec<_> = site.front_page.iter().collect();
    Ok(json!({ "settings": site, "options": link_options(app, &links).await? }))
}

pub(crate) async fn site(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
) -> Result<Response> {
    visitor.require(&ADMINISTER_SITE)?;
    Ok(visitor.page("AdminSite", site_props(&app).await?))
}

#[derive(Deserialize)]
pub(crate) struct SiteChange {
    /// The settings as they were when the form was opened.
    original: Site,
    changed: Site,
}

pub(crate) async fn save_site(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Json(SiteChange { original, changed }): Json<SiteChange>,
) -> Result<Response> {
    visitor.require(&ADMINISTER_SITE)?;
    for (field, theme) in [
        ("theme", &changed.theme),
        ("admin_theme", &changed.admin_theme),
    ] {
        if !app.assets.has_theme(theme) {
            let errors = BTreeMap::from([(field.to_owned(), "Choose a theme.".to_owned())]);
            return Ok(visitor.invalid("AdminSite", site_props(&app).await?, &errors));
        }
    }
    let errors = match app.layout.save_site(&original, &changed).await {
        Ok(()) => return Ok(Redirect::to("/admin/site").into_response()),
        Err(EntityError::Invalid(errors)) => errors,
        Err(EntityError::Conflict) => conflict("the site settings"),
        Err(error) => return Err(error.into()),
    };
    Ok(visitor.invalid("AdminSite", site_props(&app).await?, &errors))
}
