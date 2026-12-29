//! Accounts, roles and permissions.

mod account;
mod account_link;
mod api_token;
mod error;
mod login_limit;
pub mod oidc;
mod permission;
mod role;
mod role_store;
pub mod totp;
mod two_factor;
mod user;

pub use account::{Account, AccountPermissions, UserId};
pub use account_link::{AccountLink, Purpose, Verified};
pub use api_token::{ApiToken, TOKEN_DAYS};
pub use error::{Error, Result};
pub use login_limit::network;
pub use permission::{
    ADMINISTER_PERMISSIONS, ADMINISTER_USERS, CANCEL_OWN_ACCOUNT, Permission, PermissionId,
    PermissionRegistry, VIEW_PROFILES, permissions,
};
pub use role::{Grants, Role, RoleId, Roles};
pub use user::{EmailChange, LogIn, NewUser, User, UserSummary, hash_token, new_token};
