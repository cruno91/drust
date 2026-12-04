use std::collections::BTreeMap;

use axum::{
    Extension, Json,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Redirect, Response},
};
use rustpal_auth::{ApiToken, Error as AuthError, TOKEN_DAYS, UserId};
use serde::Deserialize;
use serde_json::json;

use crate::{App, Error, Result, visitor::Visitor};

fn user_id(visitor: &Visitor) -> Result<UserId> {
    visitor.account.id().ok_or(Error::Denied)
}

pub(crate) async fn show(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
) -> Result<Response> {
    let tokens = ApiToken::list(&app.db, user_id(&visitor)?).await?;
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
    Ok(visitor.page("Account", json!({ "tokens": tokens, "days": TOKEN_DAYS })))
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
