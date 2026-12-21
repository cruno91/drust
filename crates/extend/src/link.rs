use rustpal_auth::{AccountPermissions, PermissionId};
use serde::Serialize;

/// Who sees a link.
#[derive(Debug, Clone)]
pub enum Requires {
    /// Everyone who sees the administration bar, which is everyone who is
    /// logged in.
    Always,
    Permission(PermissionId),
    /// For links that several permissions lead to.
    Check(fn(&AccountPermissions) -> bool),
}

/// After the links of the modules that come with the site.
const DEFAULT_WEIGHT: i32 = 1000;

/// A link in the administration bar.
#[derive(Debug, Clone)]
pub struct AdminLink {
    pub label: String,
    pub url: String,
    pub requires: Requires,
    /// Links with lower weights come first, and those without a weight last.
    /// Links with the same weight stay in the order of their modules.
    pub weight: i32,
}

/// What the page needs to show a link.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ShownLink {
    pub label: String,
    pub url: String,
}

impl AdminLink {
    /// A link for everyone who has `permission`.
    pub fn new(label: &str, url: &str, permission: PermissionId) -> Self {
        Self::with(label, url, Requires::Permission(permission))
    }

    pub fn with(label: &str, url: &str, requires: Requires) -> Self {
        Self {
            label: label.to_owned(),
            url: url.to_owned(),
            requires,
            weight: DEFAULT_WEIGHT,
        }
    }

    #[must_use]
    pub fn weight(mut self, weight: i32) -> Self {
        self.weight = weight;
        self
    }

    pub fn is_allowed(&self, permissions: &AccountPermissions) -> bool {
        match &self.requires {
            Requires::Always => true,
            Requires::Permission(permission) => permissions.has(permission),
            Requires::Check(check) => check(permissions),
        }
    }
}
