//! What surrounds the content of a page.

mod block;
mod block_types;
mod layout;
mod link;
mod menu;
mod site;

pub use block::{Block, BlockContent, BlockType, BuiltBlock, Region, Visibility};
pub use block_types::built_in as built_in_block_types;
pub use layout::{
    ADMINISTER_BLOCKS, ADMINISTER_MENUS, ADMINISTER_SITE, Layout, Viewer, permissions,
};
pub use link::{Known, Link, LinkTarget};
pub use menu::{Menu, MenuLink};
pub use site::Site;
