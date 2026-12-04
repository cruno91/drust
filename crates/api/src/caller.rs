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
    /// Whether the token may only be used for reading.
    pub read_only: bool,
}

impl Caller {
    pub fn require(&self, permission: &PermissionId) -> Result<()> {
        if self.permissions.has(permission) {
            Ok(())
        } else {
            Err(self.denied())
        }
    }

    /// Fails for anyone who can only read.
    pub fn require_write(&self) -> Result<()> {
        if self.account.id().is_some() && self.read_only {
            let detail = "This access token can only be used for reading.";
            return Err(Problem::new(StatusCode::FORBIDDEN, detail));
        }
        if self.read_only {
            Err(self.denied())
        } else {
            Ok(())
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
        let (account, read_only) = match parts.headers.get(header::AUTHORIZATION) {
            None => (Account::anonymous(), true),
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
                let Some((user, read_only)) = found else {
                    let detail = "The access token does not work, or no longer works.";
                    return Err(Problem::new(StatusCode::UNAUTHORIZED, detail));
                };
                (user.account, read_only)
            }
        };
        let roles = Roles::load(&mut *api.db.acquire().await?).await?;
        Ok(Self {
            permissions: roles.permissions_for(&account),
            account,
            read_only,
        })
    }
}
