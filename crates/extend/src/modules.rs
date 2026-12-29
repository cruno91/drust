use std::sync::Arc;

use rustpal_auth::{AccountPermissions, PermissionRegistry};
use rustpal_core::{ContentSubscriber, FieldType, PathError, PluginRegistry, ReservedPaths};
use rustpal_entity::Content;
use rustpal_layout::BlockType;
use rustpal_system::{JobHandler, ScheduledTask, StatusCheck, StatusChecks};
use sqlx::PgPool;

use crate::{AdminLink, Method, Module, Route, SiteDefinition, link::ShownLink, normalize_path};

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("module `{0}` is added twice")]
    DuplicateModule(String),
    #[error("two pages have the same path: {0} {1}")]
    DuplicateRoute(Method, String),
    #[error("the path of the page `{0}` overlaps with the path of another page")]
    ConflictingRoute(String),
    #[error("`{0}` cannot be the path of a page")]
    InvalidRoute(String),
    /// Two modules define the same permission.
    #[error(transparent)]
    Permission(#[from] rustpal_auth::Error),
    /// Two modules define the same field type or block type.
    #[error(transparent)]
    Plugin(#[from] rustpal_core::Error),
}

/// The modules of the site, in the order that they were added.
#[derive(Clone, Default)]
pub struct Modules(Vec<Arc<dyn Module>>);

impl Modules {
    pub fn new(modules: impl IntoIterator<Item = Arc<dyn Module>>) -> Result<Self> {
        let mut all = Self::default();
        for module in modules {
            if all.0.iter().any(|other| other.id() == module.id()) {
                return Err(Error::DuplicateModule(module.id().to_owned()));
            }
            all.0.push(module);
        }
        Ok(all)
    }

    /// Adds a module, or replaces the one with the same ID. For modules that
    /// depend on settings that are only known later.
    #[must_use]
    pub fn with(mut self, module: Arc<dyn Module>) -> Self {
        match self.0.iter_mut().find(|other| other.id() == module.id()) {
            Some(existing) => *existing = module,
            None => self.0.push(module),
        }
        self
    }

    pub fn iter(&self) -> impl Iterator<Item = &Arc<dyn Module>> {
        self.0.iter()
    }

    /// Every permission on a site like `site`.
    pub fn permissions(&self, site: &SiteDefinition) -> Result<PermissionRegistry> {
        let mut defined = PermissionRegistry::default();
        for permission in self.0.iter().flat_map(|module| module.permissions(site)) {
            defined.register(permission)?;
        }
        Ok(defined)
    }

    pub fn field_types(&self) -> Result<PluginRegistry<dyn FieldType>> {
        let mut registry = PluginRegistry::default();
        for field_type in self.0.iter().flat_map(|module| module.field_types()) {
            registry.register(field_type)?;
        }
        Ok(registry)
    }

    /// Content with the field types of the modules, which cannot be given an
    /// alias that a page of a module has. Every program that works with content
    /// makes it here, so that none of them can forget either.
    pub fn content(&self, db: PgPool) -> Result<Content> {
        Ok(Content::with_field_types(db, self.field_types()?)
            .with_reserved_paths(self.reserved_paths()?))
    }

    pub fn block_types(&self) -> Result<PluginRegistry<dyn BlockType>> {
        let mut registry = PluginRegistry::default();
        for block_type in self.0.iter().flat_map(|module| module.block_types()) {
            registry.register(block_type)?;
        }
        Ok(registry)
    }

    /// The links that someone with `permissions` sees, in order.
    pub fn admin_links(&self, permissions: &AccountPermissions) -> Vec<ShownLink> {
        let mut links: Vec<AdminLink> = self
            .0
            .iter()
            .flat_map(|module| module.admin_links())
            .filter(|link| link.is_allowed(permissions))
            .collect();
        // Stable, so that equal weights keep the order of the modules.
        links.sort_by_key(|link| link.weight);
        links
            .into_iter()
            .map(|link| ShownLink {
                label: link.label,
                url: link.url,
            })
            .collect()
    }

    /// The pages of every module. Fails when a path cannot be used, or when two
    /// pages have the same method and path.
    pub fn routes(&self) -> Result<Vec<Route>> {
        let routes: Vec<Route> = self.0.iter().flat_map(|module| module.routes()).collect();
        let mut seen: Vec<(Method, String)> = vec![];
        for route in &routes {
            if !route.is_valid() {
                return Err(Error::InvalidRoute(route.path.clone()));
            }
            let key = (route.method, normalize_path(&route.path));
            if seen.contains(&key) {
                return Err(Error::DuplicateRoute(route.method, route.path.clone()));
            }
            seen.push(key);
        }
        // Paths that differ in the names of their parts, or that one catches
        // what the other has, cannot be told apart by the server.
        self.reserved_paths_of(&routes)?;
        Ok(routes)
    }

    fn reserved_paths_of(&self, routes: &[Route]) -> Result<ReservedPaths> {
        ReservedPaths::new(routes.iter().map(|route| route.path.as_str())).map_err(|error| {
            match error {
                PathError::Conflict(path) => Error::ConflictingRoute(path),
                PathError::Invalid(path) => Error::InvalidRoute(path),
            }
        })
    }

    /// The paths of the pages of the modules. Content and views cannot use them.
    pub fn reserved_paths(&self) -> Result<ReservedPaths> {
        self.reserved_paths_of(&self.routes()?)
    }

    pub fn status_checks(&self) -> StatusChecks {
        let checks: Vec<Arc<dyn StatusCheck>> = self
            .0
            .iter()
            .flat_map(|module| module.status_checks())
            .collect();
        StatusChecks::from(checks)
    }

    pub fn scheduled_tasks(&self) -> Vec<Arc<dyn ScheduledTask>> {
        self.0
            .iter()
            .flat_map(|module| module.scheduled_tasks())
            .collect()
    }

    pub fn job_handlers(&self) -> Vec<Arc<dyn JobHandler>> {
        self.0
            .iter()
            .flat_map(|module| module.job_handlers())
            .collect()
    }

    pub fn content_subscribers(&self) -> Vec<Arc<dyn ContentSubscriber>> {
        self.0
            .iter()
            .flat_map(|module| module.content_subscribers())
            .collect()
    }

    /// The jobs that pass content events to the subscribers: one that fans an
    /// event out, and one kind for each subscriber. Register them with the
    /// ones from `job_handlers`. Fails if two subscribers have the same ID.
    pub fn content_event_handlers(&self, db: &PgPool) -> Result<Vec<Arc<dyn JobHandler>>> {
        let subscribers = self.content_subscribers();
        let mut seen = std::collections::BTreeSet::new();
        let mut handlers: Vec<Arc<dyn JobHandler>> = vec![];
        for subscriber in &subscribers {
            if !seen.insert(subscriber.id().to_owned()) {
                return Err(
                    rustpal_core::Error::DuplicatePlugin(subscriber.id().to_owned()).into(),
                );
            }
            handlers.push(Arc::new(crate::events::Deliver {
                kind: crate::subscriber_job(subscriber.id()),
                subscriber: subscriber.clone(),
            }));
        }
        handlers.push(Arc::new(crate::events::FanOut {
            db: db.clone(),
            subscribers,
            kind: rustpal_entity::CONTENT_EVENT_JOB.to_owned(),
        }));
        Ok(handlers)
    }
}
