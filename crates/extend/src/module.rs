use std::sync::Arc;

use drust_auth::Permission;
use drust_core::{ContentSubscriber, FieldType};
use drust_layout::BlockType;
use drust_system::{JobHandler, ScheduledTask, StatusCheck};

use crate::{AdminLink, Migration, Route, SiteDefinition, Update, UpdateFn};

/// A feature of the site. Everything it adds is optional.
pub trait Module: Send + Sync {
    /// Lower case words and underscores. Two modules cannot have the same ID.
    fn id(&self) -> &str;

    fn label(&self) -> &str;

    /// Permissions that people can give to roles. They can depend on the
    /// content types, vocabularies and workflows of the site.
    fn permissions(&self, _site: &SiteDefinition) -> Vec<Permission> {
        vec![]
    }

    fn field_types(&self) -> Vec<Arc<dyn FieldType>> {
        vec![]
    }

    fn block_types(&self) -> Vec<Arc<dyn BlockType>> {
        vec![]
    }

    /// Links for the administration bar. Each is only shown to people who have
    /// its permission.
    fn admin_links(&self) -> Vec<AdminLink> {
        vec![]
    }

    fn status_checks(&self) -> Vec<Arc<dyn StatusCheck>> {
        vec![]
    }

    fn scheduled_tasks(&self) -> Vec<Arc<dyn ScheduledTask>> {
        vec![]
    }

    /// Handlers for the background jobs that the module adds.
    fn job_handlers(&self) -> Vec<Arc<dyn JobHandler>> {
        vec![]
    }

    /// Pages, with who may see each. The server checks that before it runs the
    /// code of the page. Two pages cannot have the same method and path.
    fn routes(&self) -> Vec<Route> {
        vec![]
    }

    /// Code that reacts to changes to content, after they are saved. Each
    /// subscriber is tried again on its own when it fails.
    fn content_subscribers(&self) -> Vec<Arc<dyn ContentSubscriber>> {
        vec![]
    }

    /// SQL for the module's own tables, which start with its ID. `drust
    /// upgrade` runs each file once, in ID order.
    fn schema(&self) -> Vec<Migration> {
        vec![]
    }

    /// Rust code that `drust upgrade` runs once on sites that already have
    /// the module, after its SQL.
    fn updates(&self) -> Vec<Update> {
        vec![]
    }

    /// Code that runs once, when a site first has the module, after its SQL.
    /// Its updates are then recorded as done, since they were for older sites.
    fn install(&self) -> Option<Arc<dyn UpdateFn>> {
        None
    }

    /// The folder of the module's Svelte pages, which `drust frontend` copies
    /// into the frontend. Name it from where the crate is built, as
    /// `Some(concat!(env!("CARGO_MANIFEST_DIR"), "/pages"))`. A page
    /// `Forecast.svelte` there is shown by `Reply::page("<module ID>/Forecast",
    /// ...)`.
    fn pages_dir(&self) -> Option<&'static str> {
        None
    }
}
