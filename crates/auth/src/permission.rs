use std::{borrow::Cow, collections::BTreeMap, fmt};

use crate::{Error, Result};

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PermissionId(Cow<'static, str>);

impl PermissionId {
    /// For permissions known at compile time.
    pub const fn new(id: &'static str) -> Self {
        Self(Cow::Borrowed(id))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// For permissions created at runtime, such as one per content type.
impl From<String> for PermissionId {
    fn from(id: String) -> Self {
        Self(Cow::Owned(id))
    }
}

impl fmt::Display for PermissionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A permission that can be granted to roles.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Permission {
    pub id: PermissionId,
    pub title: String,
    /// The module that defines it.
    pub provider: String,
    /// Only safe to grant to trusted roles.
    pub restricted: bool,
}

pub const ADMINISTER_PERMISSIONS: PermissionId = PermissionId::new("administer permissions");
pub const ADMINISTER_USERS: PermissionId = PermissionId::new("administer users");

pub const CANCEL_OWN_ACCOUNT: PermissionId = PermissionId::new("cancel own account");
pub const VIEW_PROFILES: PermissionId = PermissionId::new("view people's profiles");

/// Permissions for managing people and what they may do.
pub fn permissions() -> Vec<Permission> {
    [
        (ADMINISTER_PERMISSIONS, "Manage roles and permissions", true),
        (ADMINISTER_USERS, "Manage users", true),
        (CANCEL_OWN_ACCOUNT, "Close your own account", false),
        (
            VIEW_PROFILES,
            "See the profile fields of people on their page (also needs Manage users)",
            true,
        ),
    ]
    .map(|(id, title, restricted)| Permission {
        id,
        title: title.into(),
        provider: "user".into(),
        restricted,
    })
    .into()
}

/// Every permission defined by the installed modules.
#[derive(Debug, Default)]
pub struct PermissionRegistry {
    permissions: BTreeMap<PermissionId, Permission>,
}

impl PermissionRegistry {
    pub fn register(&mut self, permission: Permission) -> Result<()> {
        if self.contains(&permission.id) {
            return Err(Error::DuplicatePermission(permission.id));
        }
        self.permissions.insert(permission.id.clone(), permission);
        Ok(())
    }

    pub fn contains(&self, id: &PermissionId) -> bool {
        self.permissions.contains_key(id)
    }

    pub fn iter(&self) -> impl Iterator<Item = &Permission> {
        self.permissions.values()
    }
}
