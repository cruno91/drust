//! Two-factor login: the code step of logging in, setting it up, and the rule
//! that some roles have to.

use std::{collections::BTreeMap, net::SocketAddr};

use axum::{
    Extension, Json,
    extract::{ConnectInfo, Path, State},
    http::{HeaderMap, Method, StatusCode, header},
    response::{AppendHeaders, IntoResponse, Redirect, Response},
};
use drust_auth::{ADMINISTER_USERS, Error as AuthError, User, UserId, totp};
use drust_core::SecretKey;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    App, Error, Result,
    session::{audit_name, client_address, session_cookie, session_token},
    visitor::Visitor,
};

const CHALLENGE_COOKIE: &str = "login_challenge";
const CHALLENGE_SECONDS: u32 = 5 * 60;
const SETUP_PATH: &str = "/user/account/two-factor";
const WRONG_CODE: &str = "The code is incorrect.";

/// The cookie that holds the answer to a login that still needs a code. It is
/// only sent to the login pages.
pub(crate) fn challenge_cookie(
    app: &App,
    token: &str,
    max_age: u32,
) -> (header::HeaderName, String) {
    let secure = if app.secure_cookies { "; Secure" } else { "" };
    (
        header::SET_COOKIE,
        format!(
            "{CHALLENGE_COOKIE}={token}; Path=/user/login; Max-Age={max_age}; HttpOnly; SameSite=Lax{secure}"
        ),
    )
}

fn challenge_token(headers: &HeaderMap) -> Option<&str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|cookies| cookies.to_str().ok())
        .flat_map(|cookies| cookies.split("; "))
        .find_map(|cookie| cookie.strip_prefix(CHALLENGE_COOKIE)?.strip_prefix('='))
}

/// The redirect after a correct password that still needs a code.
pub(crate) fn ask_for_code(app: &App, token: &str) -> Response {
    (
        AppendHeaders([challenge_cookie(app, token, CHALLENGE_SECONDS)]),
        Redirect::to("/user/login/code"),
    )
        .into_response()
}

fn errors(field: &str, message: impl Into<String>) -> BTreeMap<String, String> {
    BTreeMap::from([(field.to_owned(), message.into())])
}

/// The person that a still-open challenge belongs to.
async fn challenged(app: &App, headers: &HeaderMap) -> Result<Option<(String, UserId)>> {
    let Some(token) = challenge_token(headers) else {
        return Ok(None);
    };
    Ok(User::challenge_user(&app.db, token)
        .await?
        .map(|id| (token.to_owned(), id)))
}

pub(crate) async fn code_form(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    headers: HeaderMap,
) -> Result<Response> {
    if challenged(&app, &headers).await?.is_none() {
        return Ok(Redirect::to("/user/login").into_response());
    }
    Ok(visitor.page("LoginCode", json!({})))
}

#[derive(Deserialize)]
pub(crate) struct Code {
    code: String,
}

pub(crate) async fn check_code(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(form): Json<Code>,
) -> Result<Response> {
    let Some((token, id)) = challenged(&app, &headers).await? else {
        return Ok(Redirect::to("/user/login").into_response());
    };
    let address = client_address(&app, &headers, peer);
    let name = id.0;
    // Without the key only recovery codes can be checked, which is how people
    // get back in after losing it.
    let key = app.secret_key.as_deref();
    let message = match User::check_second_step(&app.db, key, id, &form.code, address).await {
        Ok(true) => {
            let Some(session) = User::finish_challenge(&app.db, &token).await? else {
                return Ok(Redirect::to("/user/login").into_response());
            };
            tracing::info!(target: "audit", user = name, "logged in with a second step");
            return Ok((
                AppendHeaders([
                    session_cookie(&app, &session),
                    challenge_cookie(&app, "", 0),
                ]),
                Redirect::to("/"),
            )
                .into_response());
        }
        Ok(false) => {
            User::fail_challenge(&app.db, &token).await?;
            tracing::info!(target: "audit", user = name, "login failed: wrong code");
            WRONG_CODE.to_owned()
        }
        Err(error @ AuthError::TooManyAttempts) => {
            tracing::warn!(target: "audit", user = name, "login refused: too many wrong codes");
            error.to_string()
        }
        Err(error) => return Err(error.into()),
    };
    Ok(visitor.invalid("LoginCode", json!({}), &errors("code", message)))
}

/// The page holds a secret or recovery codes, so nothing may keep it.
fn no_store(mut response: Response) -> Response {
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
    response
}

fn user_id(visitor: &Visitor) -> Result<UserId> {
    visitor.account.id().ok_or(Error::Denied)
}

fn key(app: &App) -> Result<&SecretKey> {
    app.secret_key
        .as_deref()
        .ok_or(Error::Auth(AuthError::NoSecretKey))
}

/// Whether the person's roles are among those that must use two-factor login.
async fn is_required(app: &App, visitor: &Visitor) -> Result<bool> {
    let settings = app.content.account_settings().await?;
    Ok(settings.two_factor_roles.iter().any(|role| {
        visitor
            .account
            .roles()
            .iter()
            .any(|own| own.as_str() == role)
    }))
}

async fn props(app: &App, visitor: &Visitor) -> Result<Value> {
    let id = user_id(visitor)?;
    let enrolled = User::has_two_factor(&app.db, id).await?;
    let pending = match (&app.secret_key, enrolled) {
        (Some(key), false) => User::pending_two_factor(&app.db, key, id)
            .await?
            .map(|secret| {
                let name = visitor.user.as_ref().map_or("", |user| user.name.as_str());
                json!({
                    "secret": totp::encode_secret(&secret),
                    "uri": totp::uri(&visitor.site.name, name, &secret),
                })
            }),
        _ => None,
    };
    Ok(json!({
        "available": app.secret_key.is_some(),
        "enrolled": enrolled,
        "required": is_required(app, visitor).await?,
        "recoveryLeft": User::recovery_codes_left(&app.db, id).await?,
        "pending": pending,
        "recoveryCodes": null,
    }))
}

pub(crate) async fn show(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
) -> Result<Response> {
    Ok(no_store(
        visitor.page("AccountTwoFactor", props(&app, &visitor).await?),
    ))
}

#[derive(Deserialize)]
pub(crate) struct Start {
    password: String,
}

pub(crate) async fn start(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(form): Json<Start>,
) -> Result<Response> {
    let id = user_id(&visitor)?;
    let address = client_address(&app, &headers, peer);
    match User::start_two_factor(&app.db, key(&app)?, id, &form.password, address).await {
        Ok(_) | Err(AuthError::TwoFactorSet) => {
            Ok(no_store(Redirect::to(SETUP_PATH).into_response()))
        }
        Err(error) => {
            let (field, message) = code_error(error)?;
            invalid(&app, &visitor, field, message).await
        }
    }
}

/// The page that shows new recovery codes, once.
async fn show_codes(app: &App, visitor: &Visitor, codes: Vec<String>) -> Result<Response> {
    let mut props = props(app, visitor).await?;
    props["recoveryCodes"] = json!(codes);
    // Not kept by the browser, any cache, or the browser's history.
    Ok(visitor.sensitive("AccountTwoFactor", props))
}

/// The pages with new recovery codes answer a form. Opened again, on a reload
/// or going back where the history kept no copy of the codes, their address
/// leads to the two-factor page. It shows no codes and changes nothing.
pub(crate) async fn back_to_setup(Extension(visitor): Extension<Visitor>) -> Result<Response> {
    user_id(&visitor)?;
    Ok(Redirect::to(SETUP_PATH).into_response())
}

/// Codes can be wrong, or entered too often; everything else is a failure.
fn code_error(error: AuthError) -> Result<(&'static str, String)> {
    match error {
        AuthError::WrongCode => Ok(("code", WRONG_CODE.to_owned())),
        AuthError::WrongPassword => Ok(("password", error.to_string())),
        AuthError::TooManyAttempts => Ok(("code", error.to_string())),
        error => Err(error.into()),
    }
}

pub(crate) async fn confirm(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(form): Json<Code>,
) -> Result<Response> {
    let id = user_id(&visitor)?;
    let address = client_address(&app, &headers, peer);
    match User::confirm_two_factor(&app.db, key(&app)?, id, &form.code, address).await {
        Ok(Some(codes)) => {
            tracing::info!(target: "audit", user = audit_name(&user_name(&visitor)), "two-factor login set up");
            show_codes(&app, &visitor, codes).await
        }
        Ok(None) => invalid(&app, &visitor, "code", WRONG_CODE.to_owned()).await,
        Err(error) => {
            let (field, message) = code_error(error)?;
            invalid(&app, &visitor, field, message).await
        }
    }
}

fn user_name(visitor: &Visitor) -> String {
    visitor
        .user
        .as_ref()
        .map_or_else(String::new, |user| user.name.clone())
}

async fn invalid(app: &App, visitor: &Visitor, field: &str, message: String) -> Result<Response> {
    Ok(no_store(visitor.invalid(
        "AccountTwoFactor",
        props(app, visitor).await?,
        &errors(field, message),
    )))
}

#[derive(Deserialize)]
pub(crate) struct Disable {
    password: String,
    code: String,
}

pub(crate) async fn disable(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(form): Json<Disable>,
) -> Result<Response> {
    let id = user_id(&visitor)?;
    // Otherwise a stolen session could take away what the site asks for.
    if is_required(&app, &visitor).await? {
        return Err(Error::Denied);
    }
    let address = client_address(&app, &headers, peer);
    let key = key(&app)?;
    match User::disable_two_factor(&app.db, key, id, &form.password, &form.code, address).await {
        Ok(()) => {
            tracing::info!(target: "audit", user = audit_name(&user_name(&visitor)), "two-factor login turned off");
            Ok(Redirect::to(SETUP_PATH).into_response())
        }
        Err(error) => {
            let (field, message) = code_error(error)?;
            invalid(&app, &visitor, field, message).await
        }
    }
}

pub(crate) async fn new_recovery_codes(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(form): Json<Disable>,
) -> Result<Response> {
    let id = user_id(&visitor)?;
    let address = client_address(&app, &headers, peer);
    let key = key(&app)?;
    match User::renew_recovery_codes(&app.db, key, id, &form.password, &form.code, address).await {
        Ok(codes) => show_codes(&app, &visitor, codes).await,
        Err(error) => {
            let (field, message) = code_error(error)?;
            invalid(&app, &visitor, field, message).await
        }
    }
}

/// For administrators: someone lost their phone and their recovery codes.
pub(crate) async fn reset(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path(id): Path<i64>,
) -> Result<Response> {
    visitor.require(&ADMINISTER_USERS)?;
    let id = UserId(id);
    if visitor.account.id() == Some(id) {
        return Err(Error::Denied);
    }
    User::remove_two_factor(&app.db, id).await?;
    tracing::info!(
        target: "audit",
        user = audit_name(&user_name(&visitor)),
        affected = id.0,
        "two-factor login removed by an administrator"
    );
    Ok(Redirect::to("/admin/people").into_response())
}

/// Stops people whose role requires two-factor login from doing anything else
/// until they have set it up. Pages send them to the setup; changes are
/// refused. People who signed in through an identity provider are exempt: it
/// has its own second step.
pub(crate) async fn enforce(
    app: &App,
    visitor: &Visitor,
    method: &Method,
    path: &str,
    headers: &HeaderMap,
) -> Result<Option<Response>> {
    let (Some(id), Some(_)) = (visitor.account.id(), &visitor.user) else {
        return Ok(None);
    };
    let allowed = path == "/user/logout"
        || path.starts_with(SETUP_PATH)
        || path.starts_with("/assets/")
        || path.starts_with("/files/");
    // Without the key nobody could finish the second step, so nobody is held
    // to it: that is how a site that lost its key gets back in.
    if allowed || app.secret_key.is_none() || !is_required(app, visitor).await? {
        return Ok(None);
    }
    if User::has_two_factor(&app.db, id).await? {
        return Ok(None);
    }
    let sso = match session_token(headers) {
        Some(token) => User::is_sso_session(&app.db, token).await?,
        None => false,
    };
    if sso {
        return Ok(None);
    }
    if method == Method::GET {
        return Ok(Some(Redirect::to(SETUP_PATH).into_response()));
    }
    let props = json!({
        "status": 403,
        "message": "Set up two-factor login before you continue.",
    });
    Ok(Some(visitor.respond(
        StatusCode::FORBIDDEN,
        "Error",
        props,
        &BTreeMap::new(),
    )))
}

/// Warns when roles must use two-factor login but the site cannot check
/// codes, and says so as a problem, because people cannot log in properly.
pub(crate) struct KeyCheck {
    pub db: sqlx::PgPool,
    pub key_set: bool,
}

#[async_trait::async_trait]
impl drust_system::StatusCheck for KeyCheck {
    async fn check(&self) -> Vec<drust_system::CheckResult> {
        use drust_system::{CheckResult, Severity};
        let title = "Secret key";
        if self.key_set {
            return vec![CheckResult::new(
                title,
                Severity::Fine,
                "SECRET_KEY is set.",
            )];
        }
        let required = match drust_entity::Content::new(self.db.clone()) {
            Ok(content) => content
                .account_settings()
                .await
                .map(|settings| !settings.two_factor_roles.is_empty())
                .unwrap_or(false),
            Err(_) => false,
        };
        vec![if required {
            CheckResult::new(
                title,
                Severity::Problem,
                "Some roles must use two-factor login, but SECRET_KEY is not set, so the rule is not applied and only recovery codes work. Set SECRET_KEY, or remove the rule under People, then Account settings.",
            )
        } else {
            CheckResult::new(
                title,
                Severity::Warning,
                "SECRET_KEY is not set, so two-factor login and single sign-on cannot be used. Make one with `openssl rand -base64 32`.",
            )
        }]
    }
}
