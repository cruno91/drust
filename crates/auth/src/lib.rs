//! Accounts, roles and permissions.

mod account;
mod error;
mod login_limit;
mod permission;
mod role;
mod role_store;
mod user;

pub use account::{Account, AccountPermissions, UserId};
pub use error::{Error, Result};
pub use login_limit::network;
pub use permission::{
    ADMINISTER_PERMISSIONS, ADMINISTER_USERS, Permission, PermissionId, PermissionRegistry,
    permissions,
};
pub use role::{Grants, Role, RoleId, Roles};
pub use user::{User, UserSummary};
