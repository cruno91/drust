use crate::{PermissionId, RoleId};

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("permission `{0}` is already defined")]
    DuplicatePermission(PermissionId),
    #[error("permission `{0}` does not exist")]
    UnknownPermission(PermissionId),
    #[error("role `{0}` already exists")]
    DuplicateRole(RoleId),
    #[error("role `{0}` does not exist")]
    UnknownRole(RoleId),
    #[error("`{0}` is not a valid role ID: use lowercase letters, digits and underscores")]
    InvalidRoleId(String),
    #[error("role `{0}` is built in, so it cannot be deleted or made an administrator")]
    BuiltInRole(RoleId),
    #[error("role `{0}` is an administrator and always has every permission")]
    AdministratorRole(RoleId),
    #[error("This name is already taken.")]
    NameTaken(String),
    #[error("This email address is already used.")]
    EmailTaken(String),
    #[error("Enter a valid email address.")]
    InvalidEmail,
    #[error("Roles can be given once the account is confirmed.")]
    Unconfirmed,
    #[error("Names cannot contain @.")]
    InvalidName,
    #[error("The current password is not correct.")]
    WrongPassword,
    #[error("Enter a name.")]
    EmptyName,
    #[error("Use at least {0} characters for the password.")]
    ShortPassword(usize),
    #[error("choose how long the token works")]
    TokenLifetime,
    #[error("This is the only administrator, so the account cannot be deleted.")]
    LastAdministrator,
    #[error("Too many attempts. Try again in a while.")]
    TooManyAttempts,
    #[error("could not process the password")]
    Password(#[from] argon2::password_hash::Error),
    #[error("password task failed")]
    Task(#[from] tokio::task::JoinError),
    #[error("database query failed")]
    Database(#[from] sqlx::Error),
}
