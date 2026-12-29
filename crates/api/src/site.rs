//! What a frontend needs besides content: where a path leads, menus, the
//! settings of the site and views.

use axum::{
    Json,
    extract::{Path, Query, RawQuery, State, rejection::QueryRejection},
    response::{IntoResponse, Response},
};
use rustpal_entity::{ACCESS_CONTENT, Error as EntityError, Node, REDIRECT_TAG};
use rustpal_layout::{Link, LinkTarget, Viewer};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    Api,
    cache::Tags,
    caller::Caller,
    content::{can_view, pairs, represent_any, viewable},
    include::Options,
    problem::{Problem, Result},
};

fn content(node: &Node, uuid: &str) -> Value {
    json!({ "kind": "content", "type": node.content_type, "id": uuid, "url": node.url() })
}

/// Where a path of the site leads, if the caller may see what is there.
///
/// Everything that cannot be shown is the same `404`: a path that does not
/// exist, content that is not published, and content that the caller may not
/// see. Nothing tells them apart.
#[derive(Deserialize)]
pub(crate) struct Where {
    path: Option<String>,
}

pub(crate) async fn route(
    State(api): State<Api>,
    caller: Caller,
    query: Result<Query<Where>, QueryRejection>,
) -> Result<Response> {
    caller.require(&ACCESS_CONTENT)?;
    let Query(Where { path }) = query?;
    let path = path.ok_or_else(|| Problem::parameter("path", "Send the path, such as /about."))?;
    if !path.starts_with('/') || path.starts_with("//") || path.len() > 2000 {
        return Err(Problem::parameter("path", "It must start with one /."));
    }
    let trimmed = if path.len() > 1 {
        path.trim_end_matches('/')
    } else {
        path.as_str()
    };
    let front = if trimmed == "/" {
        api.layout
            .site()
            .await
            .ok()
            .and_then(|site| site.front_page)
    } else {
        None
    };
    let node = match &front {
        Some(LinkTarget::Node(id)) => api.content.load(*id).await?,
        Some(_) => None,
        None => match trimmed.strip_prefix("/node/").map(str::parse::<i64>) {
            Some(Ok(id)) => api.content.load(rustpal_core::EntityId(id)).await?,
            _ => api.content.load_by_alias(trimmed).await?,
        },
    };
    if let Some(node) = node {
        let allowed = can_view(&api, &caller, &node).await?;
        let Some(id) = node.id.filter(|_| allowed) else {
            return Err(Problem::not_found());
        };
        let uuid = crate::content::uuid(&api.db, id).await?;
        return Ok((
            Tags::of_nodes(std::slice::from_ref(&node)),
            Json(content(&node, &uuid)),
        )
            .into_response());
    }
    let view = match front {
        Some(LinkTarget::View(id)) => api.views.get(&id).await,
        _ => api.views.at_path(trimmed).await,
    };
    match view {
        Ok(view) if view.access(&caller.permissions).is_allowed() => Ok(Json(json!({
            "kind": "view",
            "id": view.id,
            "url": view.path,
        }))
        .into_response()),
        Ok(_) => Err(Problem::not_found()),
        // Last, as on the site, so that a redirect never hides a page.
        Err(EntityError::NotFound) => redirect(&api, &caller, trimmed).await,
        Err(error) => Err(error.into()),
    }
}

/// An old path that leads on. As on the site, it is a 404 when the caller may
/// not see where it leads.
async fn redirect(api: &Api, caller: &Caller, path: &str) -> Result<Response> {
    let Some(found) = api.content.redirect_at(path).await? else {
        return Err(Problem::not_found());
    };
    let mut tags = Tags::of(&rustpal_core::CacheMetadata::default().with_tag(REDIRECT_TAG));
    if let Some(id) = found.content {
        let Some(node) = api.content.load(id).await? else {
            return Err(Problem::not_found());
        };
        if !can_view(api, caller, &node).await? {
            return Err(Problem::not_found());
        }
        tags = Tags::of_nodes(&[node]).list();
    }
    Ok((
        tags,
        Json(json!({ "kind": "redirect", "url": found.location, "status": found.status })),
    )
        .into_response())
}

fn links(links: &[Link]) -> Vec<Value> {
    links
        .iter()
        .map(|link| {
            json!({ "label": link.label, "url": link.url, "children": self::links(&link.children) })
        })
        .collect()
}

/// A menu, without the links to what the caller may not see.
pub(crate) async fn menu(
    State(api): State<Api>,
    caller: Caller,
    Path(id): Path<String>,
) -> Result<Response> {
    caller.require(&ACCESS_CONTENT)?;
    let menu = api.layout.menu(&id).await?;
    let viewer = Viewer {
        account: &caller.account,
        permissions: &caller.permissions,
    };
    let (shown, cache) = api.layout.menu_links(&id, viewer).await?;
    let body = json!({ "id": menu.id, "label": menu.label, "links": links(&shown) });
    Ok((Tags::of(&cache), Json(body)).into_response())
}

pub(crate) async fn site(State(api): State<Api>, caller: Caller) -> Result<Response> {
    caller.require(&ACCESS_CONTENT)?;
    let site = api.layout.site().await?;
    let front_page = match site.front_page {
        Some(LinkTarget::Node(id)) => match api.content.load(id).await? {
            Some(node) if can_view(&api, &caller, &node).await? => {
                Some(content(&node, &crate::content::uuid(&api.db, id).await?))
            }
            _ => None,
        },
        Some(LinkTarget::View(id)) => match api.views.get(&id).await {
            Ok(view) if view.access(&caller.permissions).is_allowed() => {
                Some(json!({ "kind": "view", "id": view.id, "url": view.path }))
            }
            _ => None,
        },
        _ => None,
    };
    let body = json!({ "name": site.name, "front_page": front_page });
    let tags = Tags::of(&rustpal_core::CacheMetadata::default().with_tag("site"));
    Ok((tags, Json(body)).into_response())
}

#[derive(Deserialize)]
pub(crate) struct ViewPage {
    page: Option<u32>,
}

/// The results of a view, as content.
pub(crate) async fn view(
    State(api): State<Api>,
    caller: Caller,
    Path(id): Path<String>,
    RawQuery(raw): RawQuery,
    page: Result<Query<ViewPage>, QueryRejection>,
) -> Result<Response> {
    caller.require(&ACCESS_CONTENT)?;
    let Query(ViewPage { page }) = page?;
    let options = Options::parse(&pairs(raw.clone()), &api.content.types().await?)?;
    let view = api.views.get(&id).await?;
    let access = view.access(&caller.permissions);
    if !access.is_allowed() {
        return Err(caller.denied());
    }
    // What visitors may choose on the page of the view, chosen in the same
    // way: by its keys in the query. What does not fit is left out.
    let chosen: std::collections::BTreeMap<String, String> =
        pairs(raw.clone()).into_iter().collect();
    let shown = api.views.exposed(&view, &chosen).await?.view;
    let results = match api.views.run(&shown, page.unwrap_or(1)).await {
        Ok(results) => results,
        Err(EntityError::NotFound) => {
            return Err(Problem::parameter("page", "This page does not exist."));
        }
        Err(error) => return Err(error.into()),
    };
    let nodes = results.nodes;
    let nodes = viewable(&api, &caller, nodes).await?;
    let included = crate::include::included(&api, &caller, &nodes, &options).await?;
    let tags = Tags::of_nodes(&nodes);
    let mut data: Vec<_> = represent_any(&api, nodes)
        .await?
        .into_iter()
        .map(|(_, item)| item)
        .collect();
    data.iter_mut().for_each(|item| options.trim(item));
    let mut body = json!({
        "id": view.id,
        "label": view.label,
        "page": results.page,
        "pages": results.pages,
        "total": results.total,
        "data": data,
    });
    if !options.include.is_empty() {
        body["included"] = json!(included);
    }
    Ok((tags, Json(body)).into_response())
}
