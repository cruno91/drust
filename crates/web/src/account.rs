use std::{collections::BTreeMap, net::SocketAddr};

use axum::{
    Extension, Json,
    extract::{ConnectInfo, Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Redirect, Response},
};
use rustpal_auth::{
    ApiToken, CANCEL_OWN_ACCOUNT, EmailChange as AuthEmailChange, Error as AuthError, TOKEN_DAYS,
    User, UserId,
};
use rustpal_entity::{Fields, referenced_ids};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    App, Error, Result,
    accounts::{clean_profile, profile_errors},
    node::can_view,
    session::{client_address, session_token},
    visitor::Visitor,
};

/// The profile as it is stored. Values that cannot be read count as missing.
fn stored_fields(stored: &Value) -> Fields {
    serde_json::from_value(stored.clone()).unwrap_or_default()
}

fn user_id(visitor: &Visitor) -> Result<UserId> {
    visitor.account.id().ok_or(Error::Denied)
}

async fn props(app: &App, visitor: &Visitor) -> Result<Value> {
    let id = user_id(visitor)?;
    let tokens = ApiToken::list(&app.db, id).await?;
    let tokens: Vec<_> = tokens
        .iter()
        .map(|token| {
            json!({
                "id": token.id,
                "name": token.name,
                "readOnly": token.read_only,
                "expires": token.expires,
                "lastUsed": token.last_used,
            })
        })
        .collect();
    let (email, fields) = User::profile(&app.db, id).await?;
    let settings = app.content.account_settings().await?;
    // The titles of the content that the profile refers to, for those who may
    // view it. Others only get the ID, which they already have.
    let wanted: Vec<_> = referenced_ids(&stored_fields(&fields))
        .iter()
        .map(|id| id.0)
        .collect();
    let linked: Vec<_> = app
        .content
        .load_many(&wanted)
        .await?
        .iter()
        .filter(|other| can_view(visitor, other))
        .map(|other| json!({ "id": other.id, "title": other.title }))
        .collect();
    let form_fields: Vec<_> = settings
        .fields
        .iter()
        .filter_map(|field| {
            let field_type = app.content.field_types.get(&field.field_type)?;
            Some(json!({
                "name": field.name,
                "label": field.label,
                "required": field.required,
                "multiple": field.multiple,
                "widget": field_type.widget(),
                "options": [],
                "choices": field.options,
                "contentTypes": field.content_types,
            }))
        })
        .collect();
    Ok(json!({
        "tokens": tokens,
        "days": TOKEN_DAYS,
        "email": email,
        "providers": crate::sso::account_providers(app, id).await?,
        "canClose": visitor.permissions.has(&CANCEL_OWN_ACCOUNT),
        "profile": { "fields": form_fields, "values": fields, "content": linked },
    }))
}

pub(crate) async fn show(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
) -> Result<Response> {
    Ok(visitor.page("Account", props(&app, &visitor).await?))
}

#[derive(Deserialize)]
pub(crate) struct PasswordChange {
    current: String,
    new: String,
}

pub(crate) async fn change_password(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    headers: HeaderMap,
    Json(form): Json<PasswordChange>,
) -> Result<Response> {
    let id = user_id(&visitor)?;
    // A session without a token cannot exist, but if it did, every session
    // would end, which is the safe way to fail.
    let session = session_token(&headers).unwrap_or_default();
    let (field, error) =
        match User::change_password(&app.db, id, &form.current, &form.new, session).await {
            Ok(()) => {
                let (email, _) = User::profile(&app.db, id).await?;
                if let Some(email) = email {
                    let name = &visitor.site.name;
                    let text = format!(
                        "The password of your account on {name} was just changed, and your \
                         other sessions were ended.\n\nIf it was not you, reset your password \
                         now:\n\n{}\n",
                        app.link("/user/password")
                    );
                    app.send_mail(
                        &email,
                        &format!("Your password on {name} was changed"),
                        text,
                    );
                }
                return Ok(Redirect::to("/user/account").into_response());
            }
            Err(error @ AuthError::WrongPassword) => ("current", error),
            Err(error @ AuthError::ShortPassword(_)) => ("new", error),
            Err(error) => return Err(error.into()),
        };
    let errors = BTreeMap::from([(field.to_owned(), error.to_string())]);
    Ok(visitor.invalid("Account", props(&app, &visitor).await?, &errors))
}

#[derive(Deserialize)]
pub(crate) struct ProfileChange {
    #[serde(default)]
    fields: Fields,
}

pub(crate) async fn change_profile(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Json(form): Json<ProfileChange>,
) -> Result<Response> {
    let id = user_id(&visitor)?;
    let settings = app.content.account_settings().await?;
    let fields = clean_profile(&settings, form.fields);
    let (_, saved) = User::profile(&app.db, id).await?;
    let errors = profile_errors(&app, &visitor, &settings, &fields, &stored_fields(&saved)).await?;
    if errors.is_empty() {
        User::set_fields(&app.db, id, &json!(fields)).await?;
        return Ok(Redirect::to("/user/account").into_response());
    }
    Ok(visitor.invalid("Account", props(&app, &visitor).await?, &errors))
}

/// What people are told after asking to change their address. It is the same
/// whether or not someone else uses the new one.
const EMAIL_SENT: &str =
    "If this address can be used, we sent a link to it. Your address changes when you open it.";

#[derive(Deserialize)]
pub(crate) struct EmailChange {
    email: String,
    password: String,
}

/// Changes the address only once the person has proved that they own the new
/// one, and know the password, so that a stolen session is not enough to take
/// the account over.
pub(crate) async fn change_email(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(form): Json<EmailChange>,
) -> Result<Response> {
    let id = user_id(&visitor)?;
    let address = client_address(&app, &headers, peer);
    let started = match User::limit(&app.db, &format!("email:{}", id.0), address).await {
        Ok(()) => User::start_email_change(&app.db, id, &form.password, &form.email).await,
        Err(error) => Err(error),
    };
    let name = &visitor.site.name;
    let field = match started {
        Ok(AuthEmailChange::Link { email, token }) => {
            let text = format!(
                "Someone asked to use this address for an account on {name}. To confirm it, \
                 open this link within 24 hours:\n\n{}\n\nIf it was not you, ignore this \
                 message.\n",
                app.link(&format!("/user/email/{token}"))
            );
            app.send_mail(
                &email,
                &format!("Confirm your email address on {name}"),
                text,
            );
            None
        }
        // The owner is told, and the person who asked cannot tell.
        Ok(AuthEmailChange::Taken(email)) => {
            let text = format!(
                "Someone tried to use this email address for another account on {name}, but \
                 it already has one. If that was you, you do not need to do anything.\n"
            );
            app.send_mail(&email, &format!("Your account on {name}"), text);
            None
        }
        Ok(AuthEmailChange::Same) => None,
        Err(error @ AuthError::WrongPassword) => Some(("password", error)),
        Err(error @ AuthError::InvalidEmail) => Some(("email", error)),
        Err(error @ AuthError::TooManyAttempts) => Some(("email", error)),
        Err(error) => return Err(error.into()),
    };
    let mut props = props(&app, &visitor).await?;
    let Some((field, error)) = field else {
        props["emailNotice"] = json!(EMAIL_SENT);
        return Ok(visitor.page("Account", props));
    };
    let errors = BTreeMap::from([(field.to_owned(), error.to_string())]);
    Ok(visitor.invalid("Account", props, &errors))
}

#[derive(Deserialize)]
pub(crate) struct NewToken {
    name: String,
    read_only: bool,
    days: i32,
}

/// Answers with JSON instead of a page. Browsers keep the data of pages in their
/// history, and the token should not be there.
pub(crate) async fn create_token(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Json(form): Json<NewToken>,
) -> Result<Response> {
    let user = user_id(&visitor)?;
    match ApiToken::create(&app.db, user, &form.name, form.read_only, form.days).await {
        Ok(token) => Ok(Json(json!({ "token": token })).into_response()),
        Err(error @ (AuthError::EmptyName | AuthError::TokenLifetime)) => {
            let errors = BTreeMap::from([("name", error.to_string())]);
            let body = Json(json!({ "errors": errors }));
            Ok((StatusCode::UNPROCESSABLE_ENTITY, body).into_response())
        }
        Err(error) => Err(error.into()),
    }
}

pub(crate) async fn delete_token(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path(id): Path<i64>,
) -> Result<Redirect> {
    ApiToken::delete(&app.db, user_id(&visitor)?, id).await?;
    Ok(Redirect::to("/user/account"))
}

#[derive(Deserialize)]
pub(crate) struct CloseAccount {
    password: String,
}

/// People close their own account only if a role allows it. What they wrote
/// stays, with no owner: deleting content is for administrators.
pub(crate) async fn close(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(form): Json<CloseAccount>,
) -> Result<Response> {
    visitor.require(&CANCEL_OWN_ACCOUNT)?;
    let id = user_id(&visitor)?;
    let address = client_address(&app, &headers, peer);
    let closed = match User::limit(&app.db, &format!("close:{}", id.0), address).await {
        Ok(()) => User::close(&app.db, id, &form.password).await,
        Err(error) => Err(error),
    };
    let (field, error) = match closed {
        Ok(()) => {
            tracing::info!(target: "audit", affected = id.0, "account closed by its owner");
            return Ok(Redirect::to("/").into_response());
        }
        Err(error @ AuthError::WrongPassword) => ("password", error),
        Err(error @ (AuthError::TooManyAttempts | AuthError::LastAdministrator)) => {
            ("password", error)
        }
        Err(error) => return Err(error.into()),
    };
    let errors = BTreeMap::from([(field.to_owned(), error.to_string())]);
    Ok(visitor.invalid("Account", props(&app, &visitor).await?, &errors))
}
