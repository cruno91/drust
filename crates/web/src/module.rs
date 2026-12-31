//! What the web crate itself adds to the site: housekeeping for accounts and
//! checks of how the server runs.

use std::sync::Arc;

use drust_entity::Content;
use drust_extend::{Module, Modules, Route, built_in_modules, mail::MailModule};
use drust_mail::Mailer;
use drust_system::{JobHandler, ScheduledTask, StatusCheck};
use object_store::ObjectStore;
use sqlx::PgPool;

use crate::{
    Renderer, Result,
    account_tasks::DeleteStale,
    editorial::{CleanUp, RunSchedules},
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
        content: None,
        renderer: None,
        settings: Settings {
            secure_cookies: true,
            behind_proxy: false,
            secret_key: false,
        },
    });
    // Writes email to the log. `App::with_mail` replaces it with the site's
    // mailer, in the same place. It is here and not only in `App` so that
    // `drust upgrade`, which never builds an `App`, records it too.
    let mail: Arc<dyn Module> = Arc::new(MailModule(Mailer::log("drust@localhost")));
    // Through `new`, so that a module of the site cannot take the place of
    // another by using its ID.
    let all = built_in_modules(db)
        .into_iter()
        .chain([web, mail])
        .chain(added);
    Ok(Modules::new(all)?)
}

/// The module that checks how the server runs. It depends on settings that are
/// only chosen after the site is made, so `App` replaces it when they change.
#[derive(Clone)]
pub(crate) struct WebModule {
    pub db: PgPool,
    pub files: Arc<dyn ObjectStore>,
    /// Without it, scheduled changes and path jobs do not run: set by `App`.
    pub content: Option<Arc<Content>>,
    pub renderer: Option<Renderer>,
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
            Arc::new(crate::two_factor::KeyCheck {
                db: self.db.clone(),
                key_set: self.settings.secret_key,
            }),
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
        let mut tasks: Vec<Arc<dyn ScheduledTask>> = vec![
            Arc::new(DeleteStale(self.db.clone())),
            Arc::new(QueueReindex(self.db.clone())),
        ];
        if let Some(content) = &self.content {
            tasks.push(Arc::new(RunSchedules(content.clone())));
            tasks.push(Arc::new(CleanUp(content.clone())));
        }
        tasks
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use object_store::memory::InMemory;

    use super::*;
    use crate::{App, Assets};

    fn ids(modules: &Modules) -> Vec<String> {
        modules
            .iter()
            .map(|module| module.id().to_owned())
            .collect()
    }

    /// `drust upgrade` and the status page must see the same modules, or the
    /// page asks for an upgrade that `drust upgrade` never does. The order is
    /// the same too, since modules are installed in it.
    #[tokio::test]
    async fn the_server_has_the_modules_that_an_upgrade_sees() {
        let db = PgPool::connect_lazy("postgres://localhost/none").unwrap();
        let files: Arc<dyn ObjectStore> = Arc::new(InMemory::new());
        let upgraded = modules(&db, files.clone()).unwrap();
        assert!(ids(&upgraded).iter().any(|id| id == "mail"));
        let app = App::new(db, files, Assets::default(), true)
            .unwrap()
            .with_mail(Mailer::log("site@example.com"), "https://example.com")
            .with_secret_key(
                drust_core::SecretKey::parse("AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=")
                    .unwrap(),
            );
        assert_eq!(ids(app.modules()), ids(&upgraded));
    }
}
