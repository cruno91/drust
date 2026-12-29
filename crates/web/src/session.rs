use std::{
    collections::BTreeMap,
    net::{IpAddr, SocketAddr},
};

use axum::{
    Extension, Json,
    extract::{ConnectInfo, Query, State},
    http::{HeaderMap, header},
    response::{IntoResponse, Redirect, Response},
};
use rustpal_auth::{Error as AuthError, LogIn, User};
use serde::Deserialize;

use crate::{
    App, Result,
    accounts::{LoginQuery, login_props},
    visitor::Visitor,
};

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

pub(crate) fn set_cookie(
    app: &App,
    token: &str,
    max_age: u32,
) -> [(header::HeaderName, String); 1] {
    let secure = if app.secure_cookies { "; Secure" } else { "" };
    let cookie =
        format!("{COOKIE}={token}; Path=/; Max-Age={max_age}; HttpOnly; SameSite=Lax{secure}");
    [(header::SET_COOKIE, cookie)]
}

/// The header that starts a session in the browser.
pub(crate) fn session_cookie(app: &App, token: &str) -> (header::HeaderName, String) {
    let [cookie] = set_cookie(app, token, TWO_WEEKS);
    cookie
}

#[derive(Deserialize)]
pub(crate) struct Credentials {
    name: String,
    password: String,
}

pub(crate) async fn form(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    query: Query<LoginQuery>,
) -> Result<Response> {
    if visitor.user.is_some() {
        return Ok(Redirect::to("/").into_response());
    }
    Ok(visitor.page("Login", login_props(&app, Some(query)).await?))
}

/// Where the visitor is connecting from.
pub(crate) fn client_address(app: &App, headers: &HeaderMap, peer: SocketAddr) -> IpAddr {
    let forwarded = || {
        // Only the last address was added by our own proxy.
        let addresses = headers
            .get_all("x-forwarded-for")
            .iter()
            .next_back()?
            .to_str()
            .ok()?;
        addresses.rsplit(',').next()?.trim().parse().ok()
    };
    app.behind_proxy
        .then(forwarded)
        .flatten()
        .unwrap_or(peer.ip())
}

pub(crate) async fn log_in(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(form): Json<Credentials>,
) -> Result<Response> {
    let address = client_address(&app, &headers, peer);
    let error = match User::log_in_as(&app.db, &form.name, &form.password, address).await {
        Ok(LogIn::Challenge(token)) => {
            tracing::info!(target: "audit", user = %audit_name(&form.name), "password accepted, waiting for a code");
            return Ok(crate::two_factor::ask_for_code(&app, &token));
        }
        Ok(LogIn::Session(token)) => {
            tracing::info!(target: "audit", user = %audit_name(&form.name), "logged in");
            return Ok((set_cookie(&app, &token, TWO_WEEKS), Redirect::to("/")).into_response());
        }
        Ok(LogIn::WaitingForApproval) => {
            tracing::info!(target: "audit", user = %audit_name(&form.name), "login refused: waiting for approval");
            "Your account is waiting for approval by an administrator.".to_owned()
        }
        Ok(LogIn::Refused) => {
            tracing::info!(target: "audit", user = %audit_name(&form.name), "login failed: wrong name or password");
            "The name or password is incorrect.".to_owned()
        }
        Err(error @ AuthError::TooManyAttempts) => {
            tracing::info!(target: "audit", user = %audit_name(&form.name), "login refused: too many attempts");
            error.to_string()
        }
        Err(error) => return Err(error.into()),
    };
    Ok(visitor.invalid(
        "Login",
        login_props(&app, None).await?,
        &BTreeMap::from([("name".to_owned(), error)]),
    ))
}

pub(crate) async fn log_out(State(app): State<App>, headers: HeaderMap) -> Result<Response> {
    if let Some(token) = session_token(&headers) {
        User::log_out(&app.db, token).await?;
    }
    Ok((set_cookie(&app, "", 0), Redirect::to("/")).into_response())
}

/// The name as an audit event stores it. Anyone can submit a name, so it is cut.
pub(crate) fn audit_name(name: &str) -> String {
    name.chars().take(100).collect()
}
