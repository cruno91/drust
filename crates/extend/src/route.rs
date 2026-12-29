//! Pages that modules add.
//!
//! This crate cannot name the types of the web server, so a page is described
//! without them: the server builds a [`Request`] from what it knows about the
//! visitor, calls the [`Handler`], and turns the [`Reply`] into a response. The
//! server also checks [`Access`] before the handler runs, so a handler never has
//! to check who is asking, and a route cannot be made without saying who may use
//! it.

use std::{collections::BTreeMap, future::Future, sync::Arc};

use async_trait::async_trait;
use rustpal_auth::{Account, AccountPermissions, PermissionId};
use rustpal_core::CacheMetadata;
use serde_json::Value;
use sqlx::PgPool;

pub type Result<T, E = RouteError> = std::result::Result<T, E>;

/// Paths that belong to the server itself. A module cannot have pages below them.
pub const RESERVED_PREFIXES: [&str; 3] = ["/api", "/assets", "/files"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Method {
    Get,
    Post,
}

impl std::fmt::Display for Method {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Get => "GET",
            Self::Post => "POST",
        })
    }
}

/// Who may use a route. There is no value for everyone: a page for everyone
/// needs a permission that anonymous visitors have, such as `access content`.
#[derive(Debug, Clone)]
pub enum Access {
    Permission(PermissionId),
    /// For pages that several permissions lead to.
    Check(fn(&AccountPermissions) -> bool),
}

impl Access {
    pub fn is_allowed(&self, permissions: &AccountPermissions) -> bool {
        match self {
            Self::Permission(permission) => permissions.has(permission),
            Self::Check(check) => check(permissions),
        }
    }
}

/// What a handler is told about the request. The visitor is already known to
/// have the access that the route needs.
#[derive(Debug, Clone)]
pub struct Request {
    pub account: Account,
    pub permissions: AccountPermissions,
    pub db: PgPool,
    /// The `{name}` parts of the path.
    pub params: BTreeMap<String, String>,
    pub query: BTreeMap<String, String>,
    /// The JSON that was sent, or `{}`.
    pub body: Value,
}

/// What a handler answers.
#[derive(Debug, Clone)]
pub enum Reply {
    /// A page that is only for this visitor, and is not cached.
    Page { component: String, props: Value },
    /// Like `Page`, for something that is shown once, such as a secret: the
    /// browser is told not to store it, and keeps it in its history only in a
    /// form that the page makes unreadable.
    Sensitive { component: String, props: Value },
    /// A form again, with what is wrong with it (status 422).
    Invalid {
        component: String,
        props: Value,
        errors: BTreeMap<String, String>,
    },
    /// Sends the visitor to another page of this site, after a change (status
    /// 303). The server refuses anything that is not a path on this site.
    Redirect(String),
    /// A page that is the same for every visitor without an account, so that it
    /// can be kept until something in `cache` changes.
    Cached {
        component: String,
        props: Value,
        cache: CacheMetadata,
    },
}

impl Reply {
    pub fn page(component: &str, props: Value) -> Self {
        Self::Page {
            component: component.to_owned(),
            props,
        }
    }

    pub fn sensitive(component: &str, props: Value) -> Self {
        Self::Sensitive {
            component: component.to_owned(),
            props,
        }
    }

    pub fn invalid(component: &str, props: Value, errors: BTreeMap<String, String>) -> Self {
        Self::Invalid {
            component: component.to_owned(),
            props,
            errors,
        }
    }

    pub fn redirect(path: &str) -> Self {
        Self::Redirect(path.to_owned())
    }

    pub fn cached(component: &str, props: Value, cache: CacheMetadata) -> Self {
        Self::Cached {
            component: component.to_owned(),
            props,
            cache,
        }
    }
}

/// Whether `target` is a path on this site: it starts with one `/`, and says
/// nothing about another host (`//host`, `/\host`) or scheme.
pub fn is_same_site_path(target: &str) -> bool {
    let mut chars = target.chars();
    chars.next() == Some('/')
        && !matches!(chars.next(), Some('/' | '\\'))
        && !target.chars().any(|c| c.is_control() || c == '\\')
}

#[derive(Debug, thiserror::Error)]
pub enum RouteError {
    #[error("You do not have access to this page.")]
    Denied,
    #[error("This page does not exist.")]
    NotFound,
    #[error(transparent)]
    Entity(#[from] rustpal_entity::Error),
    #[error(transparent)]
    Auth(#[from] rustpal_auth::Error),
    #[error(transparent)]
    System(#[from] rustpal_system::Error),
    #[error("database query failed")]
    Database(#[from] sqlx::Error),
}

/// The code of a page.
#[async_trait]
pub trait Handler: Send + Sync {
    async fn handle(&self, request: Request) -> Result<Reply>;
}

#[async_trait]
impl<F, Fut> Handler for F
where
    F: Fn(Request) -> Fut + Send + Sync,
    Fut: Future<Output = Result<Reply>> + Send,
{
    async fn handle(&self, request: Request) -> Result<Reply> {
        self(request).await
    }
}

/// A page of a module.
#[derive(Clone)]
pub struct Route {
    /// Starts with `/`. Parts like `{id}` are given to the handler as `params`.
    pub path: String,
    pub method: Method,
    pub requires: Access,
    pub handler: Arc<dyn Handler>,
}

impl Route {
    pub fn get(path: &str, requires: Access, handler: impl Handler + 'static) -> Self {
        Self::new(Method::Get, path, requires, handler)
    }

    /// A change. Like for every change, the server refuses requests that other
    /// websites make.
    pub fn post(path: &str, requires: Access, handler: impl Handler + 'static) -> Self {
        Self::new(Method::Post, path, requires, handler)
    }

    fn new(method: Method, path: &str, requires: Access, handler: impl Handler + 'static) -> Self {
        Self {
            path: path.to_owned(),
            method,
            requires,
            handler: Arc::new(handler),
        }
    }

    /// Whether the path can be mounted.
    pub(crate) fn is_valid(&self) -> bool {
        let path = &self.path;
        path.starts_with('/')
            && !path.starts_with("//")
            && (path == "/" || !path.ends_with('/'))
            && !path.contains(['?', '#', '\\'])
            // Written the old way, or a catch-all without braces.
            && !path.split('/').any(|part| part.starts_with([':', '*']))
            && !RESERVED_PREFIXES.iter().any(|prefix| {
                path.strip_prefix(prefix)
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
            })
    }
}

/// The path with the names of its parts taken out, so that `/a/{id}` and
/// `/a/{slug}`, which cannot both be served, are equal.
pub fn normalize_path(path: &str) -> String {
    path.split('/')
        .map(|part| match part {
            part if part.starts_with("{*") => "{*}",
            part if part.starts_with('{') => "{}",
            part => part,
        })
        .collect::<Vec<_>>()
        .join("/")
}

impl std::fmt::Debug for Route {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Route")
            .field("method", &self.method)
            .field("path", &self.path)
            .field("requires", &self.requires)
            .finish_non_exhaustive()
    }
}
