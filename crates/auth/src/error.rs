use crate::{PermissionId, RoleId};

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("permission `{0}` is already defined")]
    DuplicatePermission(PermissionId),
    #[error("The permission “{0}” does not exist.")]
    UnknownPermission(PermissionId),
    #[error("A role with this ID already exists.")]
    DuplicateRole(RoleId),
    #[error("The role “{0}” does not exist.")]
    UnknownRole(RoleId),
    #[error("“{0}” is not a valid role ID. Use lowercase letters, digits and underscores.")]
    InvalidRoleId(String),
    #[error("This role is built in, so it cannot be deleted or made an administrator.")]
    BuiltInRole(RoleId),
    #[error("Administrators always have every permission, so they cannot be changed here.")]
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
    #[error("Choose how long the token works.")]
    TokenLifetime,
    #[error("This is the only administrator, so the account cannot be deleted.")]
    LastAdministrator,
    #[error("Too many attempts. Try again in a while.")]
    TooManyAttempts,
    #[error("Two-factor login is already set up.")]
    TwoFactorSet,
    /// Every way that signing in through a provider can fail looks the same
    /// to the person, so that it does not tell who has an account. The text
    /// is for the log.
    #[error("Sign-in did not work. Try again, or log in another way.")]
    SignIn(&'static str),
    #[error("{0}")]
    InvalidProvider(&'static str),
    #[error("The code is incorrect.")]
    WrongCode,
    #[error("Two-factor login needs SECRET_KEY to be set.")]
    NoSecretKey,
    #[error("a stored secret could not be read")]
    Secret(#[from] rustpal_core::SecretError),
    #[error("could not process the password")]
    Password(#[from] argon2::password_hash::Error),
    #[error("password task failed")]
    Task(#[from] tokio::task::JoinError),
    #[error("database query failed")]
    Database(#[from] sqlx::Error),
}
