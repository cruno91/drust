//! Postgres cannot store the NUL character, so a request that has one would
//! end in a server error. It is found before anything reads the request.

use axum::{
    body::{Body, to_bytes},
    extract::Request,
    http::{HeaderMap, header},
};

/// The most JSON that is looked through. It is what axum reads as JSON.
const MAX_JSON: usize = 2 * 1024 * 1024;

/// Why a request is not passed on.
#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    /// The address or the data has the NUL character.
    Nul,
    /// The JSON is bigger than any route reads.
    TooLarge,
    /// The body could not be read, for example because the client left.
    Unreadable,
}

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

/// Whether the body is JSON the way axum's `Json` decides it: the type is
/// `application`, and the subtype or its suffix is `json`, in any case.
fn is_json(headers: &HeaderMap) -> bool {
    let Some(kind) = headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
    else {
        return false;
    };
    let kind = kind.split(';').next().unwrap_or_default().trim();
    let Some((main, sub)) = kind.split_once('/') else {
        return false;
    };
    main.eq_ignore_ascii_case("application")
        && (sub.eq_ignore_ascii_case("json") || sub.to_ascii_lowercase().ends_with("+json"))
}

/// Looks for the NUL character in the path, in the query and, for JSON that
/// changes something, in the body. Gives the request back, with its body
/// ready to be read again.
///
/// # Errors
/// When the request is not to be passed on.
pub async fn without_nul(request: Request) -> Result<Request, Refused> {
    let uri = request.uri();
    let in_address = [Some(uri.path()), uri.query()]
        .into_iter()
        .flatten()
        .any(|part| part.to_ascii_lowercase().contains("%00"));
    if in_address {
        return Err(Refused::Nul);
    }
    if request.method().is_safe() || !is_json(request.headers()) {
        return Ok(request);
    }
    let (parts, body) = request.into_parts();
    let bytes = to_bytes(body, MAX_JSON).await.map_err(|error| {
        // The error of the limit says so; others come from the connection.
        if error.to_string().contains("length limit exceeded") {
            Refused::TooLarge
        } else {
            Refused::Unreadable
        }
    })?;
    if has_nul_escape(&bytes) || bytes.contains(&0) {
        return Err(Refused::Nul);
    }
    Ok(Request::from_parts(parts, Body::from(bytes)))
}

#[cfg(test)]
mod tests {
    use axum::http::{HeaderMap, HeaderValue, header};

    use super::{has_nul_escape, is_json};

    #[test]
    fn the_nul_character_is_found_in_json_text() {
        assert!(has_nul_escape(br#"{"title":"a\u0000b"}"#));
        assert!(has_nul_escape(br#"{"title":"\\\u0000"}"#));
        assert!(!has_nul_escape(br#"{"title":"a\\u0000b"}"#));
        assert!(!has_nul_escape(br#"{"title":"plain \u00e9"}"#));
    }

    #[test]
    fn json_is_recognised_in_any_case_and_with_a_suffix() {
        let with = |kind: &'static str| {
            let mut headers = HeaderMap::new();
            headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(kind));
            is_json(&headers)
        };
        assert!(with("application/json"));
        assert!(with("Application/JSON; charset=utf-8"));
        assert!(with("application/vnd.x+json"));
        assert!(!with("multipart/form-data; boundary=x"));
        assert!(!with("text/plain"));
        assert!(!is_json(&HeaderMap::new()));
    }
}
