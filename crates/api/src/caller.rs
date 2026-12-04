use axum::{
    extract::FromRequestParts,
    http::{StatusCode, request::Parts},
};
use rustpal_auth::{Account, AccountPermissions, PermissionId, Roles};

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

    async fn from_request_parts(_: &mut Parts, api: &Api) -> Result<Self> {
        let account = Account::anonymous();
        let roles = Roles::load(&mut *api.db.acquire().await?).await?;
        Ok(Self {
            permissions: roles.permissions_for(&account),
            account,
        })
    }
}
