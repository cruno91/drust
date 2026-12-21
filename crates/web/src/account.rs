use std::collections::BTreeMap;

use axum::{
    Extension, Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Redirect, Response},
};
use rustpal_auth::{ApiToken, Error as AuthError, TOKEN_DAYS, User, UserId};
use rustpal_entity::Fields;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    App, Error, Result,
    accounts::{clean_profile, profile_errors},
    session::session_token,
    visitor::Visitor,
};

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
            }))
        })
        .collect();
    Ok(json!({
        "tokens": tokens,
        "days": TOKEN_DAYS,
        "email": email,
        "profile": { "fields": form_fields, "values": fields },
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
                    )
                    .await;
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
    email: String,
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
    let mut errors = profile_errors(&app, &settings, &fields);
    if errors.is_empty() {
        match User::set_email(&app.db, id, Some(&form.email)).await {
            Ok(()) => {
                User::set_fields(&app.db, id, &json!(fields)).await?;
                return Ok(Redirect::to("/user/account").into_response());
            }
            Err(error @ (AuthError::InvalidEmail | AuthError::EmailTaken(_))) => {
                errors.insert("email".to_owned(), error.to_string());
            }
            Err(error) => return Err(error.into()),
        }
    }
    Ok(visitor.invalid("Account", props(&app, &visitor).await?, &errors))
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
