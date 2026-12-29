//! REST API, described by the OpenAPI document that it serves.

mod cache;
mod caller;
mod content;
mod include;
mod library;
mod openapi;
mod problem;
mod rate_limit;
mod site;
mod write;

use std::sync::Arc;

use axum::{
    Router,
    middleware::{from_fn, from_fn_with_state},
    routing::get,
};
use rustpal_entity::Content;
use rustpal_layout::Layout;
use rustpal_media::MediaLibrary;
use rustpal_views::Views;
use sqlx::PgPool;
use tower_http::cors::{Any, CorsLayer};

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
        }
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
            .layer(from_fn_with_state(self.clone(), rate_limit::limit))
            .layer(cors)
            .with_state(self)
    }
}
