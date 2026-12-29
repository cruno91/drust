use axum::{
    Extension, Json,
    extract::{Query, State},
    response::{IntoResponse, Redirect, Response},
};
use rustpal_entity::{ADMINISTER_REDIRECTS, Error as EntityError, normalize_path};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{App, Result, admin::actor, visitor::Visitor};

const LIST: &str = "/admin/config/redirects";
const PAGE_SIZE: i64 = 50;
/// Paths that the site answers itself, which a redirect could never be seen at.
const OWN_PATHS: [&str; 8] = [
    "/admin",
    "/user",
    "/node",
    "/taxonomy",
    "/files",
    "/assets",
    "/api",
    "/sitemap",
];

#[derive(Deserialize)]
pub(crate) struct Paging {
    page: Option<i64>,
}

async fn props(app: &App, page: i64) -> Result<Value> {
    let page = page.max(1);
    let (redirects, total) = app
        .content
        .redirects(PAGE_SIZE, (page - 1) * PAGE_SIZE)
        .await?;
    let redirects: Vec<_> = redirects
        .into_iter()
        .map(|redirect| {
            json!({
                "source": redirect.source,
                "target": redirect.target,
                "toContent": redirect.to_content,
                "status": redirect.status,
                "automatic": redirect.automatic,
            })
        })
        .collect();
    Ok(json!({
        "redirects": redirects,
        "page": page,
        "pages": (total + PAGE_SIZE - 1) / PAGE_SIZE,
    }))
}

pub(crate) async fn list(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Query(paging): Query<Paging>,
) -> Result<Response> {
    visitor.require(&ADMINISTER_REDIRECTS)?;
    Ok(visitor.page(
        "AdminRedirects",
        props(&app, paging.page.unwrap_or(1)).await?,
    ))
}

#[derive(Deserialize)]
pub(crate) struct NewRedirect {
    source: String,
    target: String,
    status: u16,
}

pub(crate) async fn create(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Json(form): Json<NewRedirect>,
) -> Result<Response> {
    visitor.require(&ADMINISTER_REDIRECTS)?;
    let own = normalize_path(&form.source).is_some_and(|source| {
        OWN_PATHS.iter().any(|path| {
            source == *path
                || source
                    .strip_prefix(path)
                    .is_some_and(|rest| rest.starts_with(['/', '-', '.']))
        })
    }) || form.source.trim() == "/robots.txt";
    let result = if own {
        Err(EntityError::invalid(
            "source",
            "A page of the site already has this path.",
        ))
    } else {
        app.content
            .add_redirect(
                &form.source,
                &form.target,
                form.status,
                visitor.account.id(),
                // The permission to manage redirects includes sending visitors
                // to other sites, which is why it is only for administrators.
                true,
            )
            .await
    };
    match result {
        Ok(()) => {
            tracing::info!(target: "audit", user = actor(&visitor), source = form.source, target = form.target, "redirect added");
            Ok(Redirect::to(LIST).into_response())
        }
        Err(EntityError::Invalid(errors)) => {
            Ok(visitor.invalid("AdminRedirects", props(&app, 1).await?, &errors))
        }
        Err(error) => Err(error.into()),
    }
}

#[derive(Deserialize)]
pub(crate) struct Removal {
    source: String,
}

pub(crate) async fn delete(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Json(form): Json<Removal>,
) -> Result<Response> {
    visitor.require(&ADMINISTER_REDIRECTS)?;
    app.content.delete_redirect(&form.source).await?;
    tracing::info!(target: "audit", user = actor(&visitor), source = form.source, "redirect deleted");
    Ok(Redirect::to(LIST).into_response())
}
