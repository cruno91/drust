//! Light or dark, as the visitor chose it.
//!
//! The choice is a `mode` cookie that the page itself sets, with no request to
//! the server. Without it, pages follow the system's setting. The server
//! writes the choice onto `<html>`, so that the first paint already has it.
//!
//! Pages for visitors who are not logged in are kept whole in the page cache
//! and shared, so the choice is added after the cache, to each answer.

use axum::{
    body::{Body, to_bytes},
    extract::Request,
    http::{HeaderMap, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};

const COOKIE: &str = "mode";
/// How every page starts, from `visitor::document`.
const HTML_START: &[u8] = b"<!doctype html>\n<html ";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    Light,
    Dark,
}

impl Mode {
    fn as_str(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    /// The visitor's choice, or nothing if they follow the system or the
    /// cookie holds anything else.
    pub(crate) fn from_headers(headers: &HeaderMap) -> Option<Self> {
        headers
            .get_all(header::COOKIE)
            .iter()
            .filter_map(|cookies| cookies.to_str().ok())
            .flat_map(|cookies| cookies.split(';'))
            .find_map(|cookie| cookie.trim().strip_prefix(COOKIE)?.strip_prefix('='))
            .and_then(|value| match value {
                "light" => Some(Self::Light),
                "dark" => Some(Self::Dark),
                _ => None,
            })
    }
}

/// The page with `data-mode` on its `<html>`, or nothing if it is not one of
/// drust's pages.
fn with_mode(html: &[u8], mode: Mode) -> Option<Vec<u8>> {
    let rest = html.strip_prefix(HTML_START)?;
    let attribute = format!(r#"data-mode="{}" "#, mode.as_str());
    let mut page = Vec::with_capacity(html.len() + attribute.len());
    page.extend_from_slice(HTML_START);
    page.extend_from_slice(attribute.as_bytes());
    page.extend_from_slice(rest);
    Some(page)
}

fn is_html(response: &Response) -> bool {
    response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.starts_with("text/html"))
}

/// Writes the visitor's choice onto pages. Everything else passes untouched.
pub(crate) async fn apply_mode(request: Request, next: Next) -> Response {
    let mode = Mode::from_headers(request.headers());
    let response = next.run(request).await;
    let Some(mode) = mode.filter(|_| is_html(&response)) else {
        return response;
    };
    let (mut parts, body) = response.into_parts();
    let body = match to_bytes(body, usize::MAX).await {
        Ok(body) => body,
        Err(error) => {
            tracing::error!(?error, "could not read the page");
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
    };
    let body = match with_mode(&body, mode) {
        Some(page) => {
            parts.headers.remove(header::CONTENT_LENGTH);
            Body::from(page)
        }
        None => Body::from(body),
    };
    Response::from_parts(parts, body)
}

#[cfg(test)]
mod tests {
    use axum::http::HeaderValue;

    use super::*;

    fn cookies(value: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(header::COOKIE, HeaderValue::from_str(value).unwrap());
        headers
    }

    #[test]
    fn the_cookie_is_found_among_others() {
        assert_eq!(
            Mode::from_headers(&cookies("session=abc; mode=dark")),
            Some(Mode::Dark)
        );
        assert_eq!(
            Mode::from_headers(&cookies("mode=light;session=abc")),
            Some(Mode::Light)
        );
    }

    #[test]
    fn anything_else_follows_the_system() {
        for value in [
            "",
            "mode=",
            "mode=Dark",
            "mode=dark\"",
            "darkmode=dark",
            "xmode=light",
        ] {
            assert_eq!(Mode::from_headers(&cookies(value)), None, "{value}");
        }
        assert_eq!(Mode::from_headers(&HeaderMap::new()), None);
    }

    #[test]
    fn the_choice_goes_onto_html() {
        let page = b"<!doctype html>\n<html lang=\"en\" data-theme=\"default\">\n<head>";
        let changed = with_mode(page, Mode::Dark).unwrap();
        assert_eq!(
            String::from_utf8(changed).unwrap(),
            "<!doctype html>\n<html data-mode=\"dark\" lang=\"en\" data-theme=\"default\">\n<head>"
        );
    }

    #[test]
    fn other_html_is_left_alone() {
        assert_eq!(with_mode(b"<p>Not a page</p>", Mode::Light), None);
        assert_eq!(with_mode(b"", Mode::Light), None);
    }
}
