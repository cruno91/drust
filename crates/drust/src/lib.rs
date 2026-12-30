//! drust: a CMS modelled on Drupal.
//!
//! This crate is the program. A site is a crate whose `main` describes it with
//! [`Site`] and runs it, so that it gets every command (`serve`, `upgrade`,
//! `export`...) with its own modules and pages:
//!
//! ```no_run
//! fn main() -> anyhow::Result<()> {
//!     drust::Site::new()
//!         // .module(weather::Weather)
//!         .pages(concat!(env!("CARGO_MANIFEST_DIR"), "/frontend/pages"))
//!         .run()
//! }
//! ```
//!
//! It also re-exports the crates a module needs, so that sites and modules
//! depend on `drust` alone, and so on the same version as the program.

mod cli;
mod frontend;

use std::{path::PathBuf, sync::Arc};

pub use drust_api as api;
pub use drust_auth as auth;
pub use drust_cache as cache;
pub use drust_core as core;
pub use drust_db as db;
pub use drust_entity as entity;
pub use drust_extend as extend;
pub use drust_extend::Module;
pub use drust_layout as layout;
pub use drust_mail as mail;
pub use drust_media as media;
pub use drust_system as system;
pub use drust_transfer as transfer;
pub use drust_upgrade as upgrade;
pub use drust_views as views;
pub use drust_web as web;
pub use drust_webhooks as webhooks;

/// The version of drust, and the Git commit it was built from when known.
pub const VERSION: &str = concat!(env!("CARGO_PKG_VERSION"), env!("DRUST_COMMIT_SUFFIX"));

/// A site: the modules it adds to drust's own, and its own Svelte pages.
#[derive(Clone, Default)]
pub struct Site {
    modules: Vec<Arc<dyn Module>>,
    pages: Option<PathBuf>,
}

impl Site {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a module. See "Writing a module" in the docs.
    #[must_use]
    pub fn module(mut self, module: impl Module + 'static) -> Self {
        self.modules.push(Arc::new(module));
        self
    }

    /// The folder of the site's own Svelte pages, which `drust frontend`
    /// gathers. A page with the name of one of drust's replaces it. Give it as
    /// `concat!(env!("CARGO_MANIFEST_DIR"), "/frontend/pages")`, since the
    /// program is not always run from the site's folder.
    #[must_use]
    pub fn pages(mut self, folder: impl Into<PathBuf>) -> Self {
        self.pages = Some(folder.into());
        self
    }

    /// Runs the command in the program's arguments: without one, the server.
    pub fn run(self) -> anyhow::Result<()> {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()?
            .block_on(cli::main(self))
    }
}
