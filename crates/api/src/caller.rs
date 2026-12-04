use axum::{
    extract::FromRequestParts,
    http::{StatusCode, header, request::Parts},
};
use rustpal_auth::{Account, AccountPermissions, ApiToken, PermissionId, Roles};

use crate::{
    Api,
    problem::{Problem, Result},
};

/// Who makes the request.
pub(crate) struct Caller {
    pub account: Account,
    pub permissions: AccountPermissions,
}

impl Caller {
    pub fn require(&self, permission: &PermissionId) -> Result<()> {
        if self.permissions.has(permission) {
            Ok(())
        } else {
            Err(self.denied())
        }
    }

    pub fn denied(&self) -> Problem {
        if self.account.id().is_none() {
            return Problem::new(StatusCode::UNAUTHORIZED, "This needs an access token.");
        }
        Problem::new(StatusCode::FORBIDDEN, "You do not have access to this.")
    }
}

impl FromRequestParts<Api> for Caller {
    type Rejection = Problem;

    async fn from_request_parts(parts: &mut Parts, api: &Api) -> Result<Self> {
        let account = match parts.headers.get(header::AUTHORIZATION) {
            None => Account::anonymous(),
            Some(value) => {
                let (scheme, token) = value
                    .to_str()
                    .ok()
                    .and_then(|value| value.split_once(' '))
                    .unwrap_or_default();
                let found = if scheme.eq_ignore_ascii_case("bearer") {
                    ApiToken::authenticate(&api.db, token.trim()).await?
                } else {
                    None
                };
                let Some((user, _)) = found else {
                    let detail = "The access token does not work, or no longer works.";
                    return Err(Problem::new(StatusCode::UNAUTHORIZED, detail));
                };
                user.account
            }
        };
        let roles = Roles::load(&mut *api.db.acquire().await?).await?;
        Ok(Self {
            permissions: roles.permissions_for(&account),
            account,
        })
    }
}
