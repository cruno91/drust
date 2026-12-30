use std::{collections::BTreeMap, net::SocketAddr, sync::Arc};

use axum::{
    body::{Body, Bytes, to_bytes},
    extract::{ConnectInfo, Request, State},
    http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, Uri, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use drust_api::ClientAddress;
use drust_auth::{Account, Roles, User};
use drust_cache::Snapshot;
use drust_core::CacheMetadata;
use drust_layout::Viewer;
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

/// Refuses the NUL character, which the database cannot store. It runs inside
/// `identify`, so that the refusal is shown as the site shows any error.
pub(crate) async fn reject_nul(request: Request, next: Next) -> Result<Response> {
    let request = drust_api::without_nul(request).await.map_err(|refused| {
        use drust_api::Refused;
        match refused {
            Refused::Nul => Error::NulCharacter,
            Refused::TooLarge => Error::TooLarge,
            Refused::Unreadable => Error::Unreadable,
        }
    })?;
    Ok(next.run(request).await)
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
        page_address(request.uri())
    );
    if let Some(page) = app.pages.get(&key).await? {
        return Ok((page.headers, page.body).into_response());
    }

    let snapshot = Snapshot::take(&app.db).await?;
    let names = query_names(request.uri());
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
    // Values that the page does not read would make a copy for each one.
    let reads = parts.extensions.get::<QueryNames>();
    if names
        .iter()
        .all(|name| reads.is_some_and(|reads| reads.0.contains(name)))
    {
        app.pages.set(key, page, &metadata, snapshot);
    }
    Ok(Response::from_parts(parts, Body::from(body)))
}

/// The names in the address that a page reads, put in its response so that the
/// copy in the cache is only kept for addresses with these.
#[derive(Clone)]
pub(crate) struct QueryNames(pub Vec<String>);

fn query_names(uri: &Uri) -> Vec<String> {
    let query = uri.query().unwrap_or_default();
    query
        .split('&')
        .filter(|part| !part.is_empty())
        .map(name_of)
        .filter(|name| !is_tracking(name))
        .map(str::to_owned)
        .collect()
}

fn name_of(part: &str) -> &str {
    part.split('=').next().unwrap_or_default()
}

/// Values that links carry for advertising and statistics. Pages do not read
/// them, so they are not part of the address that a page is kept under.
fn is_tracking(name: &str) -> bool {
    const NAMES: [&str; 14] = [
        "fbclid", "gclid", "dclid", "gbraid", "wbraid", "msclkid", "twclid", "ttclid", "yclid",
        "igshid", "mc_cid", "mc_eid", "_ga", "_gl",
    ];
    name.starts_with("utm_") || NAMES.contains(&name)
}

/// The address a page is kept under. The values in the address change what
/// pages show, such as search words and view filters, so they are part of it,
/// in a fixed order: the same choices are one page, whatever order they come in.
fn page_address(uri: &Uri) -> String {
    let Some(query) = uri.query() else {
        return uri.path().to_owned();
    };
    let mut parts: Vec<_> = query
        .split('&')
        .filter(|part| !part.is_empty() && !is_tracking(name_of(part)))
        .collect();
    if parts.is_empty() {
        return uri.path().to_owned();
    }
    parts.sort_unstable();
    format!("{}?{}", uri.path(), parts.join("&"))
}

/// Whether the page is for visitors, and not for running the site.
fn has_blocks(path: &str) -> bool {
    let parts: Vec<_> = path.split('/').skip(1).collect();
    !matches!(
        parts[..],
        ["admin", ..]
            | ["user", "account", ..]
            | ["node", "add", ..]
            | [
                "node",
                _,
                "edit" | "history" | "delete" | "schedule" | "compare" | "preview-links",
                ..
            ]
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
        head: None,
        user,
        account,
        assets: app.assets.clone(),
        modules: app.modules.clone(),
        url: request.uri().to_string(),
        inertia: request.headers().contains_key(INERTIA),
    };
    if let Some(response) = crate::two_factor::enforce(
        &app,
        &visitor,
        request.method(),
        request.uri().path(),
        request.headers(),
    )
    .await?
    {
        return Ok(response);
    }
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
    use super::*;

    #[test]
    fn pages_are_kept_under_their_values_in_a_fixed_order() {
        let address = |uri: &str| page_address(&uri.parse().unwrap());
        assert_eq!(address("/news"), "/news");
        assert_eq!(address("/news?b=2&a=1"), address("/news?a=1&b=2"));
        assert_ne!(address("/search?q=cats"), address("/search?q=dogs"));
        assert_ne!(address("/news?a=1"), address("/news"));
        // Tracking values are not part of it.
        assert_eq!(
            address("/news?utm_source=x&a=1&fbclid=2"),
            address("/news?a=1")
        );
        assert_eq!(address("/news?gclid=1"), address("/news"));
    }

    #[test]
    fn pages_for_running_the_site_have_no_blocks() {
        for path in [
            "/admin/content",
            "/user/account/two-factor",
            "/node/add/article",
            "/node/1/edit",
            "/node/1/history/3",
            "/node/1/schedule",
            "/node/1/compare",
            "/node/1/schedule/2/cancel",
            "/node/1/preview-links",
            "/node/1/preview-links/2/revoke",
        ] {
            assert!(!has_blocks(path), "{path}");
        }
        // A draft is shown as the page will look, so it keeps the site around it.
        for path in [
            "/",
            "/node/1",
            "/node/1/draft",
            "/about",
            "/search",
            "/user/login",
        ] {
            assert!(has_blocks(path), "{path}");
        }
    }
}
