//! Registering, confirming email addresses and resetting passwords.

use std::{collections::BTreeMap, net::SocketAddr};

use axum::{
    Extension, Json,
    extract::{ConnectInfo, Path, Query, State},
    http::HeaderMap,
    response::{IntoResponse, Redirect, Response},
};
use rustpal_auth::{AccountLink, Error as AuthError, NewUser, Purpose, User, Verified};
use rustpal_entity::{AccountSettings, Fields, Registration};
use rustpal_extend::mail::send_later;
use rustpal_mail::Message;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    App, Error, Result,
    session::{audit_name, client_address},
    visitor::Visitor,
};

/// What people are told after asking for a reset link. It is the same whether
/// or not the address belongs to an account.
const RESET_SENT: &str = "If an account uses this address, we sent a link to it.";

fn errors(field: &str, message: impl Into<String>) -> BTreeMap<String, String> {
    BTreeMap::from([(field.to_owned(), message.into())])
}

impl App {
    /// A link to a page of this site. Never built from the request, because
    /// anyone can send any `Host` header.
    pub(crate) fn link(&self, path: &str) -> String {
        format!("{}{path}", self.site_url.trim_end_matches('/'))
    }

    /// Queues an email as a job, after the reply was sent. The request never
    /// waits for the database or the mail server, so how long it takes does not
    /// show whether an email was sent. The link tokens are created before this,
    /// in `rustpal_auth`'s own transactions, so the job cannot share them;
    /// an unsent email then leaves a token that expires unused.
    pub(crate) fn send_mail(&self, to: &str, subject: &str, text: String) {
        let db = self.db.clone();
        let message = Message {
            to: to.to_owned(),
            subject: subject.to_owned(),
            text,
        };
        tokio::spawn(async move {
            let queued = async {
                let mut connection = db.acquire().await?;
                send_later(&mut connection, message).await?;
                Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
            };
            if let Err(error) = queued.await {
                tracing::error!(?error, "could not queue an email");
            }
        });
    }

    /// Runs work after the reply was sent. Failures are logged.
    pub(crate) fn background(
        self,
        work: impl std::future::Future<Output = std::result::Result<(), AuthError>> + Send + 'static,
    ) {
        tokio::spawn(async move {
            if let Err(error) = work.await {
                tracing::error!(?error, "background work failed");
            }
        });
    }

    async fn site_name(&self, visitor: &Visitor) -> String {
        visitor.site.name.clone()
    }
}

/// A page that only tells the person something.
pub(crate) fn notice(
    visitor: &Visitor,
    heading: &str,
    message: &str,
    link: Option<(&str, &str)>,
) -> Response {
    visitor.page(
        "Notice",
        json!({
            "heading": heading,
            "message": message,
            "link": link.map(|(url, label)| json!({ "url": url, "label": label })),
        }),
    )
}

async fn open_registration(app: &App) -> Result<Registration> {
    match app.content.account_settings().await?.registration {
        Registration::AdminsOnly => Err(Error::NotFound),
        mode => Ok(mode),
    }
}

pub(crate) async fn register_form(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
) -> Result<Response> {
    open_registration(&app).await?;
    if visitor.user.is_some() {
        return Ok(Redirect::to("/").into_response());
    }
    Ok(visitor.page("Register", json!({})))
}

#[derive(Deserialize)]
pub(crate) struct Registering {
    name: String,
    email: String,
}

pub(crate) async fn register(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(form): Json<Registering>,
) -> Result<Response> {
    open_registration(&app).await?;
    let address = client_address(&app, &headers, peer);
    let result = match User::limit(&app.db, "register", address).await {
        Ok(()) => {
            // Whoever fills in the form may not own the address, so the
            // password is chosen by whoever opens the link in the email.
            let password = User::unusable_password();
            let user = NewUser {
                name: &form.name,
                email: Some(&form.email),
                password: &password,
                roles: &[],
                active: false,
                unverified: true,
            };
            User::create_with(&app.db, user).await
        }
        Err(error) => Err(error),
    };
    let name = app.site_name(&visitor).await;
    let problem = match result {
        Ok(id) => {
            tracing::info!(target: "audit", user = %audit_name(&form.name), "account registered");
            // In the background, so that the reply is the same as for an
            // address that has an account.
            let (app, to, who) = (
                app.clone(),
                form.email.trim().to_owned(),
                form.name.trim().to_owned(),
            );
            app.clone().background(async move {
                let token = AccountLink::create(&app.db, id, Purpose::Verify).await?;
                let text = format!(
                    "Hello {who},\n\nTo finish creating your account on {name}, open this link \
                     within 24 hours. You will choose your password there.\n\n{}\n\nIf you did \
                     not ask for an account, ignore this message.\n",
                    app.link(&format!("/user/verify/{token}"))
                );
                app.send_mail(&to, &format!("Confirm your account on {name}"), text);
                Ok(())
            });
            None
        }
        // Telling people that an address has an account would help anyone who
        // wants to find out, so the owner is told by email instead.
        Err(AuthError::EmailTaken(email)) => {
            let text = format!(
                "Someone tried to create an account on {name} with this email address, but it \
                 already has one.\n\nIf that was you, you can set a new password here:\n\n{}\n",
                app.link("/user/password")
            );
            app.send_mail(&email, &format!("Your account on {name}"), text);
            None
        }
        Err(error @ (AuthError::NameTaken(_) | AuthError::EmptyName | AuthError::InvalidName)) => {
            Some(("name", error))
        }
        Err(error @ AuthError::InvalidEmail) => Some(("email", error)),
        Err(error @ AuthError::TooManyAttempts) => Some(("form", error)),
        Err(error) => return Err(error.into()),
    };
    if let Some((field, error)) = problem {
        let errors = errors(field, error.to_string());
        return Ok(visitor.invalid("Register", json!({}), &errors));
    }
    Ok(notice(
        &visitor,
        "Check your email",
        "We sent you a link to confirm your address. It works for 24 hours.",
        None,
    ))
}

/// Shows a button instead of using the link up, because programs that check
/// links in email, such as mail scanners, open them without anyone asking.
pub(crate) async fn verify_form(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path(token): Path<String>,
) -> Result<Response> {
    let Some((name, _)) = User::link_owner(&app.db, &token, Purpose::Verify).await? else {
        return Ok(invalid_link(&visitor, "/user/login", "Log in"));
    };
    Ok(confirm_page(
        &visitor,
        "Confirm your email address",
        &format!("Press the button to confirm the account {name}. Then you choose its password."),
        "Confirm my address",
    ))
}

/// A page with one button, which sends the page's own address a POST.
pub(crate) fn confirm_page(
    visitor: &Visitor,
    heading: &str,
    message: &str,
    button: &str,
) -> Response {
    visitor.page(
        "ConfirmLink",
        json!({ "heading": heading, "message": message, "button": button }),
    )
}

pub(crate) async fn verify(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path(token): Path<String>,
) -> Result<Response> {
    // Registration may have been closed after people signed up. Their accounts
    // are not activated by it.
    if open_registration(&app).await.is_err() {
        return Ok(invalid_link(&visitor, "/user/login", "Log in"));
    }
    let name = User::link_owner(&app.db, &token, Purpose::Verify)
        .await?
        .map(|(name, _)| name);
    Ok(match User::verify(&app.db, &token).await? {
        Some(choose) => {
            tracing::info!(target: "audit", user = name.as_deref(), "email address confirmed");
            Redirect::to(&format!("/user/reset/{choose}")).into_response()
        }
        None => invalid_link(&visitor, "/user/login", "Log in"),
    })
}

pub(crate) async fn email_form(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path(token): Path<String>,
) -> Result<Response> {
    if !User::email_link_is_valid(&app.db, &token).await? {
        return Ok(invalid_link(&visitor, "/user/login", "Log in"));
    }
    Ok(confirm_page(
        &visitor,
        "Confirm your new email address",
        "Press the button to use this address for your account.",
        "Confirm my address",
    ))
}

pub(crate) async fn email_confirm(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path(token): Path<String>,
) -> Result<Response> {
    let Some((old, new, name)) = User::confirm_email(&app.db, &token).await? else {
        return Ok(invalid_link(&visitor, "/user/login", "Log in"));
    };
    tracing::info!(target: "audit", user = %audit_name(&name), "email address changed");
    if let Some(old) = old {
        let name = &visitor.site.name;
        let text = format!(
            "The email address of your account on {name} was changed to {new}.\n\nIf it was not \
             you, someone else has access to your account. Contact the people who run the \
             site.\n"
        );
        app.send_mail(
            &old,
            &format!("Your email address on {name} was changed"),
            text,
        );
    }
    Ok(notice(
        &visitor,
        "Your email address is changed",
        "From now on, we use the new address.",
        Some(("/user/account", "Your account")),
    ))
}

fn invalid_link(visitor: &Visitor, url: &str, label: &str) -> Response {
    notice(
        visitor,
        "This link does not work",
        "It may be too old, or you may have used it already.",
        Some((url, label)),
    )
}

pub(crate) async fn reset_request_form(Extension(visitor): Extension<Visitor>) -> Response {
    visitor.page("ResetRequest", json!({ "sent": false }))
}

#[derive(Deserialize)]
pub(crate) struct ResetRequest {
    email: String,
}

pub(crate) async fn reset_request(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(form): Json<ResetRequest>,
) -> Result<Response> {
    let address = client_address(&app, &headers, peer);
    match User::limit_reset(&app.db, &form.email, address).await {
        Ok(()) => {}
        Err(error @ AuthError::TooManyAttempts) => {
            let errors = errors("email", error.to_string());
            return Ok(visitor.invalid("ResetRequest", json!({ "sent": false }), &errors));
        }
        Err(error) => return Err(error.into()),
    }
    // Looking the address up takes longer when it has an account, so that and
    // the email happen after the reply.
    let name = app.site_name(&visitor).await;
    let worker = app.clone();
    app.background(async move {
        let Some((to, token)) = User::reset_link(&worker.db, &form.email).await? else {
            return Ok(());
        };
        let text = format!(
            "Someone asked to reset the password of your account on {name}. To choose a new \
             one, open this link within an hour:\n\n{}\n\nChoosing a new password also logs \
             you out everywhere and deletes your access tokens. If it was not you, ignore this \
             message. Your password stays as it is.\n",
            worker.link(&format!("/user/reset/{token}"))
        );
        worker.send_mail(&to, &format!("Reset your password on {name}"), text);
        Ok(())
    });
    Ok(visitor.page(
        "ResetRequest",
        json!({ "sent": true, "message": RESET_SENT }),
    ))
}

pub(crate) async fn reset_form(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path(token): Path<String>,
) -> Result<Response> {
    let Some((name, signing_up)) = User::link_owner(&app.db, &token, Purpose::Reset).await? else {
        return Ok(invalid_link(
            &visitor,
            "/user/password",
            "Ask for a new link",
        ));
    };
    Ok(visitor.page(
        "ResetPassword",
        json!({ "name": name, "signingUp": signing_up }),
    ))
}

#[derive(Deserialize)]
pub(crate) struct NewPassword {
    password: String,
}

pub(crate) async fn reset(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path(token): Path<String>,
    Json(form): Json<NewPassword>,
) -> Result<Response> {
    let owner = User::link_owner(&app.db, &token, Purpose::Reset).await?;
    let props = |name: &str, signing_up: bool| json!({ "name": name, "signingUp": signing_up });
    let (name, signing_up) = owner.unwrap_or_default();
    // Checked first, so that a typo does not use up the link.
    if let Err(error) = User::check_password(&form.password) {
        let errors = errors("password", error.to_string());
        return Ok(visitor.invalid("ResetPassword", props(&name, signing_up), &errors));
    }
    let Some(id) = AccountLink::redeem(&app.db, &token, Purpose::Reset).await? else {
        return Ok(invalid_link(
            &visitor,
            "/user/password",
            "Ask for a new link",
        ));
    };
    User::reset_password(&app.db, id, &form.password).await?;
    if !signing_up {
        tracing::info!(target: "audit", user = %audit_name(&name), "password reset");
        return Ok(Redirect::to("/user/login?notice=reset").into_response());
    }
    let mode = app.content.account_settings().await?.registration;
    let approval = mode == Registration::VisitorsWithApproval;
    if mode == Registration::AdminsOnly {
        return Ok(invalid_link(&visitor, "/user/login", "Log in"));
    }
    Ok(match User::finish_signup(&app.db, id, approval).await? {
        Some(Verified::AwaitingApproval) => notice(
            &visitor,
            "Thank you",
            "Your address is confirmed. An administrator will approve your account soon.",
            None,
        ),
        Some(Verified::Active) => Redirect::to("/user/login?notice=welcome").into_response(),
        None => invalid_link(&visitor, "/user/login", "Log in"),
    })
}

/// What to show on the login page after something happened.
pub(crate) fn login_notice(key: Option<&str>) -> Option<&'static str> {
    match key? {
        "reset" => Some("Your password was changed. Log in with the new one."),
        "welcome" => Some("Your account is ready. Log in with your name and password."),
        _ => None,
    }
}

#[derive(Deserialize)]
pub(crate) struct LoginQuery {
    pub notice: Option<String>,
}

/// What the login page needs to know about the site.
pub(crate) async fn login_props(app: &App, query: Option<Query<LoginQuery>>) -> Result<Value> {
    let settings = app.content.account_settings().await?;
    let notice = login_notice(query.as_ref().and_then(|query| query.notice.as_deref()));
    Ok(json!({
        "canRegister": settings.registration != Registration::AdminsOnly,
        "notice": notice,
        "providers": crate::sso::login_providers(app).await?,
    }))
}

/// Profile fields that are not in the settings are dropped, and blank values
/// are not kept.
pub(crate) fn clean_profile(settings: &AccountSettings, mut fields: Fields) -> Fields {
    fields.retain(|name, values| {
        values.retain(|value| !value.is_blank());
        settings.fields.iter().any(|field| field.name == *name) && !values.is_empty()
    });
    fields
}

/// Errors in the profile fields, by `fields.<name>`.
pub(crate) async fn profile_errors(
    app: &App,
    visitor: &Visitor,
    settings: &AccountSettings,
    fields: &Fields,
    saved: &Fields,
) -> Result<BTreeMap<String, String>> {
    Ok(app
        .content
        .profile_errors(
            settings,
            fields,
            saved,
            &visitor.account,
            &visitor.permissions,
        )
        .await?)
}
