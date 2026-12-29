//! What the web crate itself adds to the site: housekeeping for accounts and
//! checks of how the server runs.

use std::sync::Arc;

use object_store::ObjectStore;
use rustpal_entity::Content;
use rustpal_extend::{Module, Modules, Route, built_in_modules};
use rustpal_system::{JobHandler, ScheduledTask, StatusCheck};
use sqlx::PgPool;

use crate::{
    Renderer, Result,
    account_tasks::DeleteStale,
    path_job::RegeneratePaths,
    reports::{Rendering, Settings, Uploads},
    search::{self, QueueReindex, SearchIndex},
};

/// Every module of the site: those of the other crates, and this crate's.
pub fn modules(db: &PgPool, files: Arc<dyn ObjectStore>) -> Result<Modules> {
    modules_with(db, files, vec![])
}

/// Like `modules`, with modules that the site adds to them.
pub fn modules_with(
    db: &PgPool,
    files: Arc<dyn ObjectStore>,
    added: Vec<Arc<dyn Module>>,
) -> Result<Modules> {
    let web: Arc<dyn Module> = Arc::new(WebModule {
        db: db.clone(),
        files,
        renderer: None,
        content: None,
        settings: Settings {
            secure_cookies: true,
            behind_proxy: false,
        },
    });
    // Through `new`, so that a module of the site cannot take the place of
    // another by using its ID.
    let all = built_in_modules(db).into_iter().chain([web]).chain(added);
    Ok(Modules::new(all)?)
}

/// The module that checks how the server runs. It depends on settings that are
/// only chosen after the site is made, so `App` replaces it when they change.
#[derive(Clone)]
pub(crate) struct WebModule {
    pub db: PgPool,
    pub files: Arc<dyn ObjectStore>,
    pub renderer: Option<Renderer>,
    /// For jobs that change content. Set once the content exists.
    pub content: Option<Arc<Content>>,
    pub settings: Settings,
}

impl Module for WebModule {
    fn id(&self) -> &str {
        "web"
    }

    fn label(&self) -> &str {
        "Accounts and server"
    }

    fn status_checks(&self) -> Vec<Arc<dyn StatusCheck>> {
        vec![
            Arc::new(Uploads(self.files.clone())),
            Arc::new(Rendering(self.renderer.clone())),
            Arc::new(self.settings),
            Arc::new(SearchIndex(self.db.clone())),
        ]
    }

    fn job_handlers(&self) -> Vec<Arc<dyn JobHandler>> {
        self.content
            .iter()
            .map(|content| -> Arc<dyn JobHandler> {
                Arc::new(RegeneratePaths {
                    db: self.db.clone(),
                    content: content.clone(),
                })
            })
            .collect()
    }

    fn routes(&self) -> Vec<Route> {
        search::routes()
    }

    fn scheduled_tasks(&self) -> Vec<Arc<dyn ScheduledTask>> {
        vec![
            Arc::new(DeleteStale(self.db.clone())),
            Arc::new(QueueReindex(self.db.clone())),
        ]
    }
}
