use drust_auth::{AccountPermissions, PermissionId};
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

/// Where a link goes in the administration sidebar. The groups come in this
/// order, with a module's own groups after the built-in ones, and links that
/// name no group last, under "Other".
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum LinkGroup {
    Content,
    Structure,
    People,
    Configuration,
    Reports,
    /// A group of the module's own, called this.
    Named(String),
    #[default]
    Other,
}

impl LinkGroup {
    /// What the sidebar calls the group.
    pub fn label(&self) -> &str {
        match self {
            Self::Content => "Content",
            Self::Structure => "Structure",
            Self::People => "People",
            Self::Configuration => "Configuration",
            Self::Reports => "Reports",
            Self::Named(label) => label,
            Self::Other => "Other",
        }
    }

    fn rank(&self) -> u8 {
        match self {
            Self::Content => 0,
            Self::Structure => 1,
            Self::People => 2,
            Self::Configuration => 3,
            Self::Reports => 4,
            Self::Named(_) => 5,
            Self::Other => 6,
        }
    }
}

/// A link in the administration bar.
#[derive(Debug, Clone)]
pub struct AdminLink {
    pub label: String,
    pub url: String,
    pub requires: Requires,
    /// Links with lower weights come first, and those without a weight last.
    /// Links with the same weight stay in the order of their modules.
    pub weight: i32,
    pub group: LinkGroup,
}

/// What the page needs to show a link.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ShownLink {
    pub label: String,
    pub url: String,
    /// The label of its group.
    pub group: String,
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
            group: LinkGroup::Other,
        }
    }

    #[must_use]
    pub fn group(mut self, group: LinkGroup) -> Self {
        self.group = group;
        self
    }

    /// Where the link goes: by its group, then by its weight.
    pub(crate) fn order(&self) -> (u8, i32) {
        (self.group.rank(), self.weight)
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
