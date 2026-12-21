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
    #[error("the name `{0}` is already taken")]
    NameTaken(String),
    #[error("the email address `{0}` is already used")]
    EmailTaken(String),
    #[error("enter a valid email address")]
    InvalidEmail,
    #[error("a name cannot contain @, so that it cannot be mistaken for an email address")]
    InvalidName,
    #[error("the current password is not correct")]
    WrongPassword,
    #[error("enter a name")]
    EmptyName,
    #[error("use at least {0} characters for the password")]
    ShortPassword(usize),
    #[error("choose how long the token works")]
    TokenLifetime,
    #[error("Too many attempts. Try again in a while.")]
    TooManyAttempts,
    #[error("could not process the password")]
    Password(#[from] argon2::password_hash::Error),
    #[error("password task failed")]
    Task(#[from] tokio::task::JoinError),
    #[error("database query failed")]
    Database(#[from] sqlx::Error),
}
