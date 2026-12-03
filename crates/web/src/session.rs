use std::collections::BTreeMap;

use axum::{
    Extension, Json,
    extract::State,
    http::{HeaderMap, header},
    response::{IntoResponse, Redirect, Response},
};
use rustpal_auth::User;
use serde::Deserialize;
use serde_json::json;

use crate::{App, Result, visitor::Visitor};

const COOKIE: &str = "session";
const TWO_WEEKS: u32 = 14 * 24 * 60 * 60;

pub(crate) fn session_token(headers: &HeaderMap) -> Option<&str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|cookies| cookies.to_str().ok())
        .flat_map(|cookies| cookies.split("; "))
        .find_map(|cookie| cookie.strip_prefix(COOKIE)?.strip_prefix('='))
}

fn set_cookie(app: &App, token: &str, max_age: u32) -> [(header::HeaderName, String); 1] {
    let secure = if app.secure_cookies { "; Secure" } else { "" };
    let cookie =
        format!("{COOKIE}={token}; Path=/; Max-Age={max_age}; HttpOnly; SameSite=Lax{secure}");
    [(header::SET_COOKIE, cookie)]
}

#[derive(Deserialize)]
pub(crate) struct Credentials {
    name: String,
    password: String,
}

pub(crate) async fn form(Extension(visitor): Extension<Visitor>) -> Response {
    if visitor.user.is_some() {
        return Redirect::to("/").into_response();
    }
    visitor.page("Login", json!({}))
}

pub(crate) async fn log_in(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Json(form): Json<Credentials>,
) -> Result<Response> {
    Ok(
        match User::log_in(&app.db, &form.name, &form.password).await? {
            Some(token) => (set_cookie(&app, &token, TWO_WEEKS), Redirect::to("/")).into_response(),
            None => {
                let error = "The name or password is incorrect.".to_owned();
                visitor.invalid(
                    "Login",
                    json!({}),
                    &BTreeMap::from([("name".to_owned(), error)]),
                )
            }
        },
    )
}

pub(crate) async fn log_out(State(app): State<App>, headers: HeaderMap) -> Result<Response> {
    if let Some(token) = session_token(&headers) {
        User::log_out(&app.db, token).await?;
    }
    Ok((set_cookie(&app, "", 0), Redirect::to("/")).into_response())
}
