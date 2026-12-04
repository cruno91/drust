//! REST API, described by the OpenAPI document that it serves.

mod caller;
mod content;
mod library;
mod openapi;
mod problem;
mod rate_limit;
mod write;

use std::sync::Arc;

use axum::{Router, middleware::from_fn_with_state, routing::get};
use rustpal_entity::Content;
use rustpal_media::MediaLibrary;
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
    limiter: rate_limit::Limiter,
}

impl Api {
    pub fn new(db: PgPool, content: Arc<Content>, media: MediaLibrary) -> Self {
        Self {
            db,
            content,
            media,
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
            .fallback(problem::not_found)
            .method_not_allowed_fallback(problem::method_not_allowed)
            .layer(from_fn_with_state(self.clone(), rate_limit::limit))
            .layer(cors)
            .with_state(self)
    }
}
