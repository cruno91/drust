//! REST API, described by the OpenAPI document that it serves.

mod cache;
mod caller;
mod content;
mod editorial;
mod include;
mod library;
mod nul;
mod openapi;
mod problem;
mod query;
mod rate_limit;
mod site;
mod write;

use std::sync::Arc;

use axum::{
    Router,
    extract::Request,
    middleware::{Next, from_fn, from_fn_with_state},
    response::{IntoResponse, Response},
    routing::{delete, get, post},
};
use rustpal_entity::Content;
use rustpal_layout::Layout;
use rustpal_media::MediaLibrary;
use rustpal_views::Views;
use sqlx::PgPool;
use tower_http::cors::{Any, CorsLayer};

pub use nul::{Refused, without_nul};
pub use rate_limit::ClientAddress;

/// Where the site makes the API available.
pub const BASE_PATH: &str = "/api/v1";

#[derive(Clone)]
pub struct Api {
    db: PgPool,
    content: Arc<Content>,
    media: MediaLibrary,
    views: Views,
    layout: Layout,
    limiter: rate_limit::Limiter,
    /// The address of the site, for the links in `meta`.
    site_url: String,
}

impl Api {
    pub fn new(db: PgPool, content: Arc<Content>, media: MediaLibrary) -> Self {
        // Menus only need the links, so the block types are not needed.
        let views = Views::new(db.clone(), content.clone());
        let layout = Layout::with_block_types(
            db.clone(),
            content.clone(),
            views.clone(),
            media.clone(),
            rustpal_core::PluginRegistry::default(),
        );
        Self {
            db,
            content,
            media,
            views,
            layout,
            limiter: rate_limit::Limiter::default(),
            site_url: "http://localhost".to_owned(),
        }
    }

    /// The address that canonical links and images are made from.
    #[must_use]
    pub fn with_site_url(mut self, site_url: &str) -> Self {
        self.site_url = site_url.to_owned();
        self
    }

    /// Requests need a [`ClientAddress`] extension.
    pub fn router(self) -> Router {
        // Any website may call the API from a browser. It ignores cookies, so
        // that does not let them act as their visitors.
        let cors = CorsLayer::new()
            .allow_origin(Any)
            .allow_methods(Any)
            .allow_headers(Any)
            .expose_headers(Any);
        Router::new()
            .route("/openapi.json", get(openapi::document))
            .route("/content/{type}", get(content::list).post(write::create))
            .route(
                "/content/{type}/{id}",
                get(content::show)
                    .patch(write::update)
                    .delete(write::delete),
            )
            .route(
                "/content/{type}/{id}/schedule",
                post(editorial::create_schedule),
            )
            .route(
                "/content/{type}/{id}/schedule/{schedule}",
                delete(editorial::cancel_schedule),
            )
            .route("/preview/{token}", get(editorial::preview))
            .route("/terms/{vocabulary}", get(library::terms))
            .route("/media", get(library::media_list))
            .route("/media/{id}", get(library::media))
            .route("/route", get(site::route))
            .route("/menus/{id}", get(site::menu))
            .route("/site", get(site::site))
            .route("/views/{id}", get(site::view))
            .fallback(problem::not_found)
            .method_not_allowed_fallback(problem::method_not_allowed)
            .layer(from_fn(cache::http_cache))
            .layer(from_fn(refuse_nul))
            .layer(from_fn_with_state(self.clone(), rate_limit::limit))
            .layer(cors)
            .with_state(self)
    }
}

/// Refuses requests with the NUL character, in the format of the API.
async fn refuse_nul(request: Request, next: Next) -> Response {
    use axum::http::StatusCode;
    match without_nul(request).await {
        Ok(request) => next.run(request).await,
        Err(Refused::Nul) => problem::Problem::new(
            StatusCode::BAD_REQUEST,
            "Text cannot contain the NUL character.",
        )
        .into_response(),
        Err(Refused::TooLarge) => {
            problem::Problem::new(StatusCode::PAYLOAD_TOO_LARGE, "The request is too large.")
                .into_response()
        }
        Err(Refused::Unreadable) => {
            problem::Problem::new(StatusCode::BAD_REQUEST, "The request could not be read.")
                .into_response()
        }
    }
}
