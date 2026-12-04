//! What surrounds the content of a page.

mod block;
mod block_types;
mod layout;
mod link;
mod menu;

pub use block::{Block, BlockContent, BlockType, BuiltBlock, Region, Visibility};
pub use layout::{ADMINISTER_BLOCKS, ADMINISTER_MENUS, Layout, Viewer, permissions};
pub use link::{Link, LinkTarget};
pub use menu::{Menu, MenuLink};
