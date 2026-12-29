//! REST API, described by the OpenAPI document that it serves.

mod caller;
mod content;
mod library;
mod nul;
mod openapi;
mod problem;
mod rate_limit;
mod write;

use std::sync::Arc;

use axum::{
    Router,
    extract::Request,
    middleware::{Next, from_fn, from_fn_with_state},
    response::{IntoResponse, Response},
    routing::get,
};
use rustpal_entity::Content;
use rustpal_media::MediaLibrary;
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
