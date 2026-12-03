use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};

use crate::{Account, AccountPermissions, Error, PermissionId, PermissionRegistry, Result};

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RoleId(String);

impl RoleId {
    pub fn new(id: impl Into<String>) -> Result<Self> {
        let id = id.into();
        let valid = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_';
        if id.is_empty() || !id.chars().all(valid) {
            return Err(Error::InvalidRoleId(id));
        }
        Ok(Self(id))
    }

    /// The role of every visitor who is not logged in.
    pub fn anonymous() -> Self {
        Self("anonymous".into())
    }

    /// The role of every logged-in user.
    pub fn authenticated() -> Self {
        Self("authenticated".into())
    }

    pub fn is_built_in(&self) -> bool {
        matches!(self.0.as_str(), "anonymous" | "authenticated")
    }
}

impl RoleId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for RoleId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Grants {
    /// Every permission, including ones added later.
    All,
    Only(BTreeSet<PermissionId>),
}

impl Grants {
    pub(crate) fn none() -> Self {
        Self::Only(BTreeSet::new())
    }

    pub fn contains(&self, permission: &PermissionId) -> bool {
        match self {
            Self::All => true,
            Self::Only(permissions) => permissions.contains(permission),
        }
    }

    pub(crate) fn merge(self, other: &Self) -> Self {
        match (self, other) {
            (Self::Only(mut permissions), Self::Only(more)) => {
                permissions.extend(more.iter().cloned());
                Self::Only(permissions)
            }
            _ => Self::All,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Role {
    pub(crate) id: RoleId,
    pub(crate) label: String,
    pub(crate) grants: Grants,
}

impl Role {
    pub fn new(id: RoleId, label: impl Into<String>) -> Self {
        Self {
            id,
            label: label.into(),
            grants: Grants::none(),
        }
    }

    /// A role that has every permission.
    pub fn administrator(id: RoleId, label: impl Into<String>) -> Result<Self> {
        if id.is_built_in() {
            return Err(Error::BuiltInRole(id));
        }
        Ok(Self {
            id,
            label: label.into(),
            grants: Grants::All,
        })
    }

    pub fn id(&self) -> &RoleId {
        &self.id
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn grants(&self) -> &Grants {
        &self.grants
    }
}

/// The site's roles. Always includes the two built-in ones.
#[derive(Debug, Clone)]
pub struct Roles {
    pub(crate) roles: BTreeMap<RoleId, Role>,
}

impl Default for Roles {
    fn default() -> Self {
        let built_in = [
            Role::new(RoleId::anonymous(), "Anonymous user"),
            Role::new(RoleId::authenticated(), "Authenticated user"),
        ];
        Self {
            roles: built_in
                .into_iter()
                .map(|role| (role.id.clone(), role))
                .collect(),
        }
    }
}

impl Roles {
    pub fn add(&mut self, role: Role) -> Result<()> {
        if self.roles.contains_key(&role.id) {
            return Err(Error::DuplicateRole(role.id));
        }
        self.roles.insert(role.id.clone(), role);
        Ok(())
    }

    pub fn remove(&mut self, id: &RoleId) -> Result<Role> {
        if id.is_built_in() {
            return Err(Error::BuiltInRole(id.clone()));
        }
        self.roles
            .remove(id)
            .ok_or_else(|| Error::UnknownRole(id.clone()))
    }

    pub fn get(&self, id: &RoleId) -> Option<&Role> {
        self.roles.get(id)
    }

    pub fn iter(&self) -> impl Iterator<Item = &Role> {
        self.roles.values()
    }

    pub fn grant(
        &mut self,
        id: &RoleId,
        permission: &PermissionId,
        defined: &PermissionRegistry,
    ) -> Result<()> {
        if !defined.contains(permission) {
            return Err(Error::UnknownPermission(permission.clone()));
        }
        self.permissions_mut(id)?.insert(permission.clone());
        Ok(())
    }

    pub fn revoke(&mut self, id: &RoleId, permission: &PermissionId) -> Result<()> {
        self.permissions_mut(id)?.remove(permission);
        Ok(())
    }

    fn permissions_mut(&mut self, id: &RoleId) -> Result<&mut BTreeSet<PermissionId>> {
        let role = self
            .roles
            .get_mut(id)
            .ok_or_else(|| Error::UnknownRole(id.clone()))?;
        match &mut role.grants {
            Grants::All => Err(Error::AdministratorRole(id.clone())),
            Grants::Only(permissions) => Ok(permissions),
        }
    }

    /// Everything the account's roles allow. Deleted roles grant nothing.
    pub fn permissions_for(&self, account: &Account) -> AccountPermissions {
        let grants = account
            .roles()
            .iter()
            .filter_map(|id| self.get(id))
            .fold(Grants::none(), |grants, role| grants.merge(&role.grants));
        AccountPermissions::new(grants)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Permission, UserId};

    const EDIT: PermissionId = PermissionId::new("edit any article content");
    const VIEW: PermissionId = PermissionId::new("access content");

    fn defined() -> PermissionRegistry {
        let mut registry = PermissionRegistry::default();
        for id in [EDIT, VIEW] {
            registry
                .register(Permission {
                    title: id.to_string(),
                    id,
                    provider: "node".into(),
                    restricted: false,
                })
                .unwrap();
        }
        registry
    }

    fn role_id(id: &str) -> RoleId {
        RoleId::new(id).unwrap()
    }

    fn user(roles: &[&str]) -> Account {
        Account::user(UserId(1), roles.iter().map(|id| role_id(id)))
    }

    #[test]
    fn users_combine_their_roles_with_the_authenticated_role() {
        let mut roles = Roles::default();
        roles.add(Role::new(role_id("editor"), "Editor")).unwrap();
        roles.grant(&role_id("editor"), &EDIT, &defined()).unwrap();
        roles
            .grant(&RoleId::authenticated(), &VIEW, &defined())
            .unwrap();

        let editor = roles.permissions_for(&user(&["editor"]));
        assert!(editor.has(&EDIT) && editor.has(&VIEW));
        let member = roles.permissions_for(&user(&[]));
        assert!(!member.has(&EDIT) && member.has(&VIEW));
        let anonymous = roles.permissions_for(&Account::anonymous());
        assert!(!anonymous.has(&EDIT) && !anonymous.has(&VIEW));
    }

    #[test]
    fn revoking_or_deleting_removes_access() {
        let mut roles = Roles::default();
        let editor = role_id("editor");
        roles.add(Role::new(editor.clone(), "Editor")).unwrap();
        roles.grant(&editor, &EDIT, &defined()).unwrap();
        roles.grant(&editor, &VIEW, &defined()).unwrap();

        roles.revoke(&editor, &EDIT).unwrap();
        assert!(!roles.permissions_for(&user(&["editor"])).has(&EDIT));
        roles.remove(&editor).unwrap();
        assert!(!roles.permissions_for(&user(&["editor"])).has(&VIEW));
    }

    #[test]
    fn administrators_have_every_permission_and_cannot_lose_one() {
        let mut roles = Roles::default();
        let admin = role_id("administrator");
        roles
            .add(Role::administrator(admin.clone(), "Administrator").unwrap())
            .unwrap();

        let added_later = PermissionId::from("create recipe content".to_owned());
        assert!(
            roles
                .permissions_for(&user(&["administrator"]))
                .has(&added_later)
        );
        assert!(matches!(
            roles.revoke(&admin, &EDIT),
            Err(Error::AdministratorRole(_))
        ));
    }

    #[test]
    fn built_in_roles_are_protected() {
        let mut roles = Roles::default();
        for id in [RoleId::anonymous(), RoleId::authenticated()] {
            assert!(matches!(roles.remove(&id), Err(Error::BuiltInRole(_))));
            assert!(matches!(
                Role::administrator(id.clone(), "x"),
                Err(Error::BuiltInRole(_))
            ));
            assert!(matches!(
                roles.add(Role::new(id, "x")),
                Err(Error::DuplicateRole(_))
            ));
        }
    }

    #[test]
    fn mistakes_are_reported() {
        let mut roles = Roles::default();
        let typo = PermissionId::new("acess content");
        assert!(matches!(
            roles.grant(&RoleId::anonymous(), &typo, &defined()),
            Err(Error::UnknownPermission(_))
        ));
        let missing = role_id("missing");
        assert!(matches!(
            roles.grant(&missing, &VIEW, &defined()),
            Err(Error::UnknownRole(_))
        ));
        assert!(RoleId::new("").is_err());
        assert!(RoleId::new("Site Editor").is_err());
    }
}
