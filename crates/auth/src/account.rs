use std::collections::BTreeSet;

use rustpal_core::{Access, CacheMetadata};

use crate::{Grants, PermissionId, RoleId};

/// Cache tag for anything that depends on what roles allow.
pub(crate) const ROLES_TAG: &str = "roles";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct UserId(pub i64);

/// Who is making a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    id: Option<UserId>,
    roles: BTreeSet<RoleId>,
}

impl Account {
    pub fn anonymous() -> Self {
        Self {
            id: None,
            roles: BTreeSet::from([RoleId::anonymous()]),
        }
    }

    /// A logged-in user. They always have the authenticated role, and never the
    /// anonymous one.
    pub fn user(id: UserId, roles: impl IntoIterator<Item = RoleId>) -> Self {
        let mut roles: BTreeSet<_> = roles.into_iter().collect();
        roles.remove(&RoleId::anonymous());
        roles.insert(RoleId::authenticated());
        Self {
            id: Some(id),
            roles,
        }
    }

    /// `None` for anonymous visitors.
    pub fn id(&self) -> Option<UserId> {
        self.id
    }

    pub fn roles(&self) -> &BTreeSet<RoleId> {
        &self.roles
    }
}

/// What an account may do, from [`Roles::permissions_for`](crate::Roles::permissions_for).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountPermissions {
    grants: Grants,
}

impl AccountPermissions {
    pub(crate) fn new(grants: Grants) -> Self {
        Self { grants }
    }

    pub fn has(&self, permission: &PermissionId) -> bool {
        self.grants.contains(permission)
    }

    /// Whether any of the account's permissions passes the test.
    pub fn has_any(&self, test: impl Fn(&PermissionId) -> bool) -> bool {
        match &self.grants {
            Grants::All => true,
            Grants::Only(permissions) => permissions.iter().any(test),
        }
    }

    /// Allows access if the account has the permission. Otherwise the result is
    /// neutral, so another check can still allow it.
    pub fn check(&self, permission: &PermissionId) -> Access {
        let access = if self.has(permission) {
            Access::allowed()
        } else {
            Access::neutral(format!("requires the `{permission}` permission"))
        };
        access.with_cache(Self::cache_metadata())
    }

    /// What a page depends on when it is shown only to people with some
    /// permission: the permissions of the visitor, which change when a role
    /// does. Merge it into the cache metadata of such a page.
    pub fn cache_metadata() -> CacheMetadata {
        CacheMetadata::default()
            .with_context("user.permissions")
            .with_tag(ROLES_TAG)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustpal_core::AccessResult;

    const VIEW: PermissionId = PermissionId::new("access content");
    const EDIT: PermissionId = PermissionId::new("edit any article content");

    fn viewer() -> AccountPermissions {
        AccountPermissions::new(Grants::Only(BTreeSet::from([VIEW])))
    }

    #[test]
    fn checks_combine_and_vary_by_permissions() {
        let either = viewer().check(&EDIT).or(viewer().check(&VIEW));
        assert!(either.is_allowed());
        assert_eq!(either.cache.contexts, ["user.permissions"]);

        let both = viewer().check(&EDIT).and(viewer().check(&VIEW));
        assert_eq!(both.result, AccessResult::Neutral);
        assert!(both.reason.unwrap().contains(EDIT.as_str()));
    }

    #[test]
    fn a_forbidden_check_overrides_a_permission() {
        assert!(
            !viewer()
                .check(&VIEW)
                .or(Access::forbidden("archived"))
                .is_allowed()
        );
    }

    #[test]
    fn logged_in_users_never_have_the_anonymous_role() {
        let account = Account::user(UserId(1), [RoleId::anonymous()]);
        assert_eq!(account.roles(), &BTreeSet::from([RoleId::authenticated()]));
    }
}
