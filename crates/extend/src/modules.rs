use std::sync::Arc;

use rustpal_auth::{AccountPermissions, PermissionRegistry};
use rustpal_core::{FieldType, PluginRegistry};
use rustpal_layout::BlockType;
use rustpal_system::{ScheduledTask, StatusCheck, StatusChecks};

use crate::{AdminLink, Method, Module, Route, SiteDefinition, link::ShownLink, normalize_path};

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("module `{0}` is added twice")]
    DuplicateModule(String),
    #[error("two pages have the same path: {0} {1}")]
    DuplicateRoute(Method, String),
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
        Ok(routes)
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
}
