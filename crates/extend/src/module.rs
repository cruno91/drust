use std::sync::Arc;

use rustpal_auth::Permission;
use rustpal_core::{ContentSubscriber, FieldType};
use rustpal_layout::BlockType;
use rustpal_system::{JobHandler, ScheduledTask, StatusCheck};

use crate::{AdminLink, Route, SiteDefinition};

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
}
