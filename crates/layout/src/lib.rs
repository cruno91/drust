//! What surrounds the content of a page.

mod layout;
mod link;
mod menu;

pub use layout::{ADMINISTER_MENUS, Layout, Viewer, permissions};
pub use link::{Link, LinkTarget};
pub use menu::{Menu, MenuLink};
