//! Signing in with an identity provider (OpenID Connect), and the pages that
//! administrators use to set providers up.

use std::{collections::BTreeMap, net::SocketAddr};

use axum::{
    Extension, Json,
    extract::{ConnectInfo, Path, Query, State},
    http::{HeaderMap, header},
    response::{AppendHeaders, IntoResponse, Redirect, Response},
};
use rustpal_auth::{
    ADMINISTER_USERS, Error as AuthError, User,
    oidc::{self, Answer, NewAccounts, Provider, ProviderSettings, SignedIn},
};
use rustpal_core::SecretKey;
use rustpal_entity::Registration;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    App, Error, Result,
    accounts::notice,
    session::{audit_name, client_address, session_cookie},
    visitor::Visitor,
};

const STATE_COOKIE: &str = "sso_state";
const STATE_SECONDS: u32 = 10 * 60;
/// What everyone is told when a sign-in does not work, whatever the reason.
const FAILED: &str = "Sign-in did not work. Try again, or log in another way.";

fn state_cookie(app: &App, state: &str, max_age: u32) -> (header::HeaderName, String) {
    let secure = if app.secure_cookies { "; Secure" } else { "" };
    // Lax, so that it comes back when the provider sends the person here.
    (
        header::SET_COOKIE,
        format!(
            "{STATE_COOKIE}={state}; Path=/user/sso; Max-Age={max_age}; HttpOnly; SameSite=Lax{secure}"
        ),
    )
}

fn cookie_state(headers: &HeaderMap) -> &str {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|cookies| cookies.to_str().ok())
        .flat_map(|cookies| cookies.split("; "))
        .find_map(|cookie| cookie.strip_prefix(STATE_COOKIE)?.strip_prefix('='))
        .unwrap_or_default()
}

fn callback(app: &App, provider: &str) -> String {
    app.link(&format!("/user/sso/{provider}/callback"))
}

fn failed(visitor: &Visitor) -> Response {
    notice(
        visitor,
        "Sign-in did not work",
        FAILED,
        Some(("/user/login", "Log in")),
    )
}

fn secret_key(app: &App) -> Option<&SecretKey> {
    app.secret_key.as_deref()
}

/// Sends the person to the provider.
async fn start(
    app: &App,
    visitor: &Visitor,
    headers: &HeaderMap,
    peer: SocketAddr,
    provider: &str,
    link: bool,
) -> Result<Response> {
    let link_user = if link {
        Some(visitor.account.id().ok_or(Error::Denied)?)
    } else {
        None
    };
    let Some(key) = secret_key(app) else {
        return Ok(failed(visitor));
    };
    let address = client_address(app, headers, peer);
    let callback = callback(app, provider);
    match oidc::begin(&app.db, key, provider, &callback, link_user, address).await {
        Ok(started) => Ok((
            AppendHeaders([state_cookie(app, &started.state, STATE_SECONDS)]),
            Redirect::to(&started.url),
        )
            .into_response()),
        Err(AuthError::SignIn(reason)) => {
            tracing::info!(target: "audit", provider, reason, "single sign-on could not start");
            Ok(failed(visitor))
        }
        Err(AuthError::TooManyAttempts) => {
            tracing::info!(target: "audit", provider, "single sign-on refused: too many open");
            Ok(notice(
                visitor,
                "Too many sign-in attempts",
                "Try again in a few minutes.",
                Some(("/user/login", "Log in")),
            ))
        }
        Err(error) => Err(error.into()),
    }
}

pub(crate) async fn sign_in(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Path(provider): Path<String>,
) -> Result<Response> {
    if visitor.user.is_some() {
        return Ok(Redirect::to("/").into_response());
    }
    start(&app, &visitor, &headers, peer, &provider, false).await
}

/// For someone who is logged in and adds a provider to their account.
pub(crate) async fn link(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Path(provider): Path<String>,
) -> Result<Response> {
    start(&app, &visitor, &headers, peer, &provider, true).await
}

#[derive(Deserialize)]
pub(crate) struct Answered {
    code: Option<String>,
    state: Option<String>,
}

pub(crate) async fn finish(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    headers: HeaderMap,
    Path(provider): Path<String>,
    Query(answered): Query<Answered>,
) -> Result<Response> {
    let Some(key) = secret_key(&app) else {
        return Ok(failed(&visitor));
    };
    // The provider sends no code when the person said no.
    let (Some(code), Some(state)) = (&answered.code, &answered.state) else {
        return Ok(failed(&visitor));
    };
    let accounts = match app.content.account_settings().await?.registration {
        Registration::AdminsOnly => NewAccounts::Closed,
        Registration::Visitors => NewAccounts::Open,
        Registration::VisitorsWithApproval => NewAccounts::NeedsApproval,
    };
    let answer = Answer {
        code,
        state,
        cookie_state: cookie_state(&headers),
    };
    let result = oidc::finish(
        &app.db,
        key,
        &provider,
        &callback(&app, &provider),
        &answer,
        visitor.account.id(),
        accounts,
    )
    .await;
    let forget = state_cookie(&app, "", 0);
    match result {
        Ok(SignedIn::User(id)) => {
            let session = User::start_session(&app.db, id, true).await?;
            tracing::info!(target: "audit", provider, user = id.0, "logged in through single sign-on");
            Ok((
                AppendHeaders([session_cookie(&app, &session), forget]),
                Redirect::to("/"),
            )
                .into_response())
        }
        Ok(SignedIn::Linked(id)) => {
            tracing::info!(target: "audit", provider, user = id.0, "provider linked to an account");
            Ok((AppendHeaders([forget]), Redirect::to("/user/account")).into_response())
        }
        Ok(SignedIn::AwaitingApproval) => {
            tracing::info!(target: "audit", provider, "account made through single sign-on, waiting for approval");
            let page = notice(
                &visitor,
                "Account created",
                "An administrator has to approve your account before you can log in.",
                Some(("/", "Home")),
            );
            Ok((AppendHeaders([forget]), page).into_response())
        }
        Err(AuthError::SignIn(reason)) => {
            tracing::info!(target: "audit", provider, reason, "single sign-on failed");
            Ok((AppendHeaders([forget]), failed(&visitor)).into_response())
        }
        Err(error) => Err(error.into()),
    }
}

pub(crate) async fn unlink(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path(provider): Path<String>,
) -> Result<Response> {
    let id = visitor.account.id().ok_or(Error::Denied)?;
    oidc::unlink(&app.db, id, &provider).await?;
    tracing::info!(target: "audit", provider, user = id.0, "provider unlinked from an account");
    Ok(Redirect::to("/user/account").into_response())
}

/// The providers to offer on the login page.
pub(crate) async fn login_providers(app: &App) -> Result<Value> {
    if app.secret_key.is_none() {
        return Ok(json!([]));
    }
    let providers = Provider::enabled(&app.db).await?;
    Ok(json!(
        providers
            .into_iter()
            .map(|(id, label)| json!({ "id": id, "label": label }))
            .collect::<Vec<_>>()
    ))
}

/// What the account page shows about providers.
pub(crate) async fn account_providers(app: &App, user: rustpal_auth::UserId) -> Result<Value> {
    if app.secret_key.is_none() {
        return Ok(json!([]));
    }
    let linked = oidc::identities(&app.db, user).await?;
    let providers = Provider::enabled(&app.db).await?;
    Ok(json!(
        providers
            .into_iter()
            .map(|(id, label)| json!({ "linked": linked.iter().any(|(own, _)| *own == id), "id": id, "label": label }))
            .collect::<Vec<_>>()
    ))
}

async fn admin_props(app: &App) -> Result<Value> {
    let providers: Vec<_> = Provider::list(&app.db)
        .await?
        .into_iter()
        .map(|provider| {
            json!({
                "id": provider.id,
                "label": provider.label,
                "issuer": provider.issuer,
                "clientId": provider.client_id,
                "hasSecret": provider.has_secret,
                "enabled": provider.enabled,
                "linkByEmail": provider.link_by_email,
                "callback": callback(app, &provider.id),
            })
        })
        .collect();
    Ok(json!({
        "providers": providers,
        "secretKeySet": app.secret_key.is_some(),
        "callbackBase": app.link("/user/sso/"),
    }))
}

pub(crate) async fn admin(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
) -> Result<Response> {
    visitor.require(&ADMINISTER_USERS)?;
    Ok(visitor.page("AdminSso", admin_props(&app).await?))
}

#[derive(Deserialize)]
pub(crate) struct ProviderForm {
    id: String,
    label: String,
    issuer: String,
    #[serde(rename = "clientId")]
    client_id: String,
    #[serde(default, rename = "clientSecret")]
    client_secret: String,
    enabled: bool,
    #[serde(default, rename = "linkByEmail")]
    link_by_email: bool,
}

pub(crate) async fn save(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Json(form): Json<ProviderForm>,
) -> Result<Response> {
    visitor.require(&ADMINISTER_USERS)?;
    let Some(key) = secret_key(&app) else {
        let errors = BTreeMap::from([(
            "form".to_owned(),
            "Set SECRET_KEY on the server before adding a provider.".to_owned(),
        )]);
        return Ok(visitor.invalid("AdminSso", admin_props(&app).await?, &errors));
    };
    let settings = ProviderSettings {
        id: &form.id,
        label: &form.label,
        issuer: &form.issuer,
        client_id: &form.client_id,
        client_secret: Some(&form.client_secret),
        enabled: form.enabled,
        link_by_email: form.link_by_email,
    };
    match Provider::save(&app.db, key, &settings).await {
        Ok(()) => {
            let actor = visitor
                .user
                .as_ref()
                .map_or_else(String::new, |u| u.name.clone());
            tracing::info!(target: "audit", user = audit_name(&actor), provider = form.id.trim(), "single sign-on provider saved");
            Ok(Redirect::to("/admin/people/sso").into_response())
        }
        Err(error @ AuthError::InvalidProvider(_)) => {
            let errors = BTreeMap::from([("form".to_owned(), error.to_string())]);
            Ok(visitor.invalid("AdminSso", admin_props(&app).await?, &errors))
        }
        Err(error) => Err(error.into()),
    }
}

pub(crate) async fn delete(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path(id): Path<String>,
) -> Result<Response> {
    visitor.require(&ADMINISTER_USERS)?;
    Provider::delete(&app.db, &id).await?;
    let actor = visitor
        .user
        .as_ref()
        .map_or_else(String::new, |u| u.name.clone());
    tracing::info!(target: "audit", user = audit_name(&actor), provider = id, "single sign-on provider deleted");
    Ok(Redirect::to("/admin/people/sso").into_response())
}
