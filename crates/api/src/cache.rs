//! HTTP caching of what everyone sees: `ETag`, 304 and `Cache-Tag`.

use std::convert::Infallible;

use axum::{
    body::{Body, to_bytes},
    extract::Request,
    http::{HeaderValue, Method, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, IntoResponseParts, Response, ResponseParts},
};

use crate::problem::Problem;
use rustpal_core::{CacheMetadata, Entity};
use rustpal_entity::{NODE_LIST_TAG, Node};
use sha2::{Digest, Sha256};

/// The longest response that is hashed for its `ETag`.
const LIMIT: usize = 16 * 1024 * 1024;

/// The cache tags of what a response shows, for a CDN that purges by tag.
/// Handlers add it to their response; the middleware turns it into the
/// `Cache-Tag` header.
#[derive(Debug, Clone, Default)]
pub(crate) struct Tags(Vec<String>);

impl Tags {
    pub fn of_nodes(nodes: &[Node]) -> Self {
        Self(nodes.iter().filter_map(Node::cache_tag).collect())
    }

    pub fn of(cache: &CacheMetadata) -> Self {
        Self(cache.tags.iter().cloned().collect())
    }

    /// Also changes when content is added or removed.
    #[must_use]
    pub fn list(mut self) -> Self {
        self.0.push(NODE_LIST_TAG.to_owned());
        self
    }
}

impl IntoResponseParts for Tags {
    type Error = Infallible;

    fn into_response_parts(self, mut response: ResponseParts) -> Result<ResponseParts, Infallible> {
        response.extensions_mut().insert(self);
        Ok(response)
    }
}

fn etag_of(body: &[u8]) -> String {
    let hash = Sha256::digest(body);
    let hex: String = hash
        .iter()
        .take(16)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("\"{hex}\"")
}

/// Whether `If-None-Match` names the version. Weak and strong compare the
/// same way for this.
fn matches(header: &HeaderValue, etag: &str) -> bool {
    let Ok(text) = header.to_str() else {
        return false;
    };
    text.split(',')
        .map(|tag| tag.trim().trim_start_matches("W/"))
        .any(|tag| tag == "*" || tag == etag)
}

/// Answers can be kept by caches when they are the same for everyone: those
/// without an access token. What a token shows is for that person only.
pub(crate) async fn http_cache(request: Request, next: Next) -> Response {
    cached(request, next, LIMIT).await
}

async fn cached(request: Request, next: Next, limit: usize) -> Response {
    let is_read = request.method() == Method::GET;
    let with_token = request.headers().contains_key(header::AUTHORIZATION);
    let wanted = request.headers().get(header::IF_NONE_MATCH).cloned();
    let response = next.run(request).await;
    // Answers that say they are not to be stored, such as previews, stay so.
    let no_store = response
        .headers()
        .get(header::CACHE_CONTROL)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.contains("no-store"));
    if !is_read || response.status() != StatusCode::OK || no_store {
        return response;
    }
    let (mut parts, body) = response.into_parts();
    parts
        .headers
        .insert(header::VARY, HeaderValue::from_static("Authorization"));
    let tags = parts.extensions.remove::<Tags>();
    if with_token {
        parts.headers.insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("private, no-cache"),
        );
        return Response::from_parts(parts, body);
    }
    let Ok(bytes) = to_bytes(body, limit).await else {
        // Not an empty body that looks like an answer.
        return Problem::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "The answer is larger than 16 MB. Ask for fewer items with `limit`, `include` or `fields`.",
        )
        .into_response();
    };
    let etag = etag_of(&bytes);
    if let Ok(value) = HeaderValue::from_str(&etag) {
        parts.headers.insert(header::ETAG, value);
    }
    parts.headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=0, s-maxage=60"),
    );
    if let Some(Tags(tags)) = tags {
        let safe: Vec<_> = tags
            .iter()
            .filter(|tag| tag.bytes().all(|byte| byte.is_ascii_graphic()))
            .map(String::as_str)
            .collect();
        if let Ok(value) = HeaderValue::from_str(&safe.join(" ")) {
            parts.headers.insert("cache-tag", value);
        }
    }
    if wanted.is_some_and(|wanted| matches(&wanted, &etag)) {
        parts.status = StatusCode::NOT_MODIFIED;
        parts.headers.remove(header::CONTENT_LENGTH);
        parts.headers.remove(header::CONTENT_TYPE);
        return Response::from_parts(parts, Body::empty());
    }
    Response::from_parts(parts, Body::from(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn if_none_match_accepts_lists_weak_tags_and_a_star() {
        let tag = "\"abc\"";
        for header in ["\"abc\"", "W/\"abc\"", "\"x\", \"abc\"", "*"] {
            assert!(
                matches(&HeaderValue::from_str(header).unwrap(), tag),
                "{header}"
            );
        }
        assert!(!matches(&HeaderValue::from_static("\"abd\""), tag));
    }

    #[tokio::test]
    async fn an_answer_over_the_limit_is_a_413_that_names_it_and_not_an_empty_body() {
        use axum::{Router, middleware::from_fn, routing::get};
        use tower::ServiceExt;
        let app = Router::new()
            .route("/big", get(|| async { "x".repeat(100) }))
            .route("/small", get(|| async { "x" }))
            .layer(from_fn(|request, next| cached(request, next, 10)));
        let big = app
            .clone()
            .oneshot(Request::get("/big").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(big.status(), StatusCode::PAYLOAD_TOO_LARGE);
        let body = to_bytes(big.into_body(), usize::MAX).await.unwrap();
        assert!(String::from_utf8_lossy(&body).contains("16 MB"));
        let small = app
            .oneshot(Request::get("/small").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(small.status(), StatusCode::OK);
    }

    #[test]
    fn the_etag_is_32_hex_digits_of_the_hash() {
        assert_eq!(etag_of(b"").len(), 34);
        assert_ne!(etag_of(b"a"), etag_of(b"b"));
    }
}
