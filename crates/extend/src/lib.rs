//! The module API: how features are added to the site without editing lists
//! in other crates.
//!
//! A module is a Rust type that implements [`Module`] and is compiled into the
//! `drust` program. The program collects its modules into [`Modules`] once,
//! and everything that used to have a hard-coded list (permissions, field
//! types, block types, links in the administration bar, status checks and
//! scheduled tasks) asks `Modules` instead.
//!
//! The modules of the crates that sit below this one are in [`built_in`]. They
//! are here, and not in their own crates, because a block type needs the layout
//! crate and a status check needs the system crate, so those crates cannot
//! depend on this one.

mod built_in;
mod events;
mod link;
pub mod mail;
mod module;
mod modules;
mod route;
mod site;
mod upgrade;
mod webhooks;

pub use built_in::{all as built_in_modules, auth, entity, layout, media, system, views};
pub use events::subscriber_job;
pub use link::{AdminLink, LinkGroup, Requires, ShownLink};
pub use module::Module;
pub use modules::{Error, Modules, Result};
pub use route::{
    Access, Handler, Method, RESERVED_PREFIXES, Reply, Request, Route, RouteError,
    is_same_site_path, normalize_path,
};
pub use site::SiteDefinition;
pub use upgrade::{
    Migration, Stage, Update, UpdateContext, UpdateError, UpdateFn,
    is_valid_id as is_valid_update_id,
};
pub use webhooks::{webhooks, webhooks_with};
