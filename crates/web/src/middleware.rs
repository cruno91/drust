use std::{collections::BTreeMap, net::SocketAddr, sync::Arc};

use axum::{
    body::{Body, Bytes, to_bytes},
    extract::{ConnectInfo, Request, State},
    http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use rustpal_api::ClientAddress;
use rustpal_auth::{Account, Roles, User};
use rustpal_cache::Snapshot;
use rustpal_core::CacheMetadata;
use rustpal_layout::Viewer;
use serde_json::json;

use crate::{
    App, Result,
    error::{Error, Failure},
    session::{client_address, session_token},
    visitor::{INERTIA, PageData, Visitor, document},
};

const CONTENT_SECURITY_POLICY: &str = "default-src 'self'; style-src 'self' 'unsafe-inline'; \
    img-src 'self' data:; base-uri 'self'; frame-ancestors 'none'";

#[derive(Clone)]
pub(crate) struct CachedPage {
    headers: HeaderMap,
    body: Bytes,
}

/// Refuses changes requested by other websites, and reloads outdated pages.
pub(crate) async fn guard(State(app): State<App>, request: Request, next: Next) -> Response {
    let headers = request.headers();
    if !request.method().is_safe() && is_cross_site(headers) {
        return (StatusCode::FORBIDDEN, "Cross-site request refused.").into_response();
    }
    let outdated = request.method() == Method::GET
        && headers.contains_key(INERTIA)
        && text(headers, "x-inertia-version") != Some(app.assets.version());
    if outdated {
        let location = HeaderName::from_static("x-inertia-location");
        return (
            StatusCode::CONFLICT,
            [(location, request.uri().to_string())],
        )
            .into_response();
    }

    let mut response = next.run(request).await;
    response.headers_mut().insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(CONTENT_SECURITY_POLICY),
    );
    response
}

/// The most JSON that is looked through for the NUL character.
const MAX_JSON: usize = 2 * 1024 * 1024;

/// Whether JSON text has the NUL character, written as `\u0000`. A backslash
/// that is itself escaped (`\\u0000`) is only the letters.
fn has_nul_escape(json: &[u8]) -> bool {
    const ESCAPE: &[u8] = b"\\u0000";
    json.windows(ESCAPE.len()).enumerate().any(|(at, window)| {
        window.eq_ignore_ascii_case(ESCAPE) && {
            let slashes = json[..at]
                .iter()
                .rev()
                .take_while(|byte| **byte == b'\\')
                .count();
            slashes % 2 == 0
        }
    })
}

/// Postgres cannot store the NUL character, so a request that has one would
/// end in a server error. It is refused here, for every page, in the address
/// and in JSON bodies.
pub(crate) async fn reject_nul(request: Request, next: Next) -> Response {
    let in_address = request
        .uri()
        .query()
        .is_some_and(|query| query.to_ascii_lowercase().contains("%00"));
    let is_json = text(request.headers(), "content-type")
        .is_some_and(|kind| kind.starts_with("application/json"));
    if in_address {
        return Error::NulCharacter.into_response();
    }
    if !is_json || request.method().is_safe() {
        return next.run(request).await;
    }
    let (parts, body) = request.into_parts();
    let Ok(bytes) = to_bytes(body, MAX_JSON).await else {
        return StatusCode::PAYLOAD_TOO_LARGE.into_response();
    };
    if has_nul_escape(&bytes) || bytes.contains(&0) {
        return Error::NulCharacter.into_response();
    }
    next.run(Request::from_parts(parts, Body::from(bytes)))
        .await
}

fn is_cross_site(headers: &HeaderMap) -> bool {
    if let Some(site) = text(headers, "sec-fetch-site") {
        return !matches!(site, "same-origin" | "none");
    }
    // Older browsers only send the origin. Other clients send neither, and do
    // not attach anyone's cookies by themselves.
    text(headers, "origin").is_some_and(|origin| {
        origin.split_once("://").map(|(_, host)| host) != text(headers, "host")
    })
}

fn text<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name)?.to_str().ok()
}

/// Reuses pages for visitors who are not logged in. They all see the same.
pub(crate) async fn cache_pages(
    State(app): State<App>,
    request: Request,
    next: Next,
) -> Result<Response> {
    if request.method() != Method::GET || session_token(request.headers()).is_some() {
        return Ok(next.run(request).await);
    }
    let key = format!(
        "{} {}",
        request.headers().contains_key(INERTIA),
        request.uri()
    );
    if let Some(page) = app.pages.get(&key).await? {
        return Ok((page.headers, page.body).into_response());
    }

    let snapshot = Snapshot::take(&app.db).await?;
    let mut response = next.run(request).await;
    let Some(metadata) = response.extensions().get::<CacheMetadata>().cloned() else {
        return Ok(response);
    };
    if let (Some(renderer), Some(PageData(page))) =
        (&app.renderer, response.extensions_mut().remove())
    {
        match renderer.render(&page).await {
            Ok(rendered) => {
                *response.body_mut() = document(&page, &app.assets, Some(&rendered)).into();
                response.headers_mut().remove(header::CONTENT_LENGTH);
            }
            Err(error) => {
                // The browser renders this page instead. It is not cached, so
                // the next visitor gets another attempt.
                tracing::warn!(?error, "could not render the page");
                return Ok(response);
            }
        }
    }
    let (parts, body) = response.into_parts();
    let body = match to_bytes(body, usize::MAX).await {
        Ok(body) => body,
        Err(error) => {
            tracing::error!(?error, "could not read the page");
            return Ok(StatusCode::INTERNAL_SERVER_ERROR.into_response());
        }
    };
    let page = CachedPage {
        headers: parts.headers.clone(),
        body: body.clone(),
    };
    app.pages.set(key, page, &metadata, snapshot);
    Ok(Response::from_parts(parts, Body::from(body)))
}

/// Whether the page is for visitors, and not for running the site.
fn has_blocks(path: &str) -> bool {
    let parts: Vec<_> = path.split('/').skip(1).collect();
    !matches!(
        parts[..],
        ["admin", ..]
            | ["user", "account", ..]
            | ["node", "add", ..]
            | ["node", _, "edit" | "history" | "delete", ..]
    )
}

/// Works out who the visitor is, and shows them any error as a page.
pub(crate) async fn identify(
    State(app): State<App>,
    mut request: Request,
    next: Next,
) -> Result<Response> {
    let user = match session_token(request.headers()) {
        Some(token) => User::from_session(&app.db, token).await?,
        None => None,
    };
    let account = user
        .as_ref()
        .map_or_else(Account::anonymous, |user| user.account.clone());
    let roles = Roles::load(&mut *app.db.acquire().await?).await?;
    let permissions = roles.permissions_for(&account);
    let blocks = if has_blocks(request.uri().path()) {
        let viewer = Viewer {
            account: &account,
            permissions: &permissions,
        };
        Some(Arc::new(
            app.layout
                .build_blocks(request.uri().path(), viewer)
                .await?,
        ))
    } else {
        None
    };
    let visitor = Visitor {
        permissions,
        site: app.layout.site().await?,
        blocks,
        content_type: None,
        user,
        account,
        assets: app.assets.clone(),
        modules: app.modules.clone(),
        url: request.uri().to_string(),
        inertia: request.headers().contains_key(INERTIA),
    };
    request.extensions_mut().insert(visitor.clone());

    let response = next.run(request).await;
    let Some(Failure(message)) = response.extensions().get() else {
        return Ok(response);
    };
    let status = response.status();
    let props = json!({ "status": status.as_u16(), "message": message });
    Ok(visitor.respond(status, "Error", props, &BTreeMap::new()))
}

/// Tells the API where requests come from.
pub(crate) async fn add_client_address(
    State(app): State<App>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    mut request: Request,
    next: Next,
) -> Response {
    let address = client_address(&app, request.headers(), peer);
    request.extensions_mut().insert(ClientAddress(address));
    next.run(request).await
}

#[cfg(test)]
mod tests {
    use super::has_nul_escape;

    #[test]
    fn the_nul_character_is_found_in_json_text() {
        assert!(has_nul_escape(br#"{"title":"a\u0000b"}"#));
        assert!(has_nul_escape(br#"{"title":"\\\u0000"}"#));
        assert!(!has_nul_escape(br#"{"title":"a\\u0000b"}"#));
        assert!(!has_nul_escape(br#"{"title":"plain \u00e9"}"#));
    }
}
