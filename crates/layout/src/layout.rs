use std::sync::Arc;

use rustpal_auth::{Account, AccountPermissions, Permission, PermissionId};
use rustpal_core::PluginRegistry;
use rustpal_entity::{Content, Result};
use rustpal_media::MediaLibrary;
use rustpal_views::Views;
use sqlx::PgPool;

use crate::{BlockType, block_types};

pub const ADMINISTER_MENUS: PermissionId = PermissionId::new("administer menus");

pub const ADMINISTER_BLOCKS: PermissionId = PermissionId::new("administer blocks");

pub const ADMINISTER_SITE: PermissionId = PermissionId::new("administer site");

pub fn permissions() -> Vec<Permission> {
    [
        (ADMINISTER_MENUS, "Manage menus"),
        (ADMINISTER_BLOCKS, "Manage blocks"),
        (ADMINISTER_SITE, "Manage site settings"),
    ]
    .map(|(id, title)| Permission {
        id,
        title: title.into(),
        provider: "layout".into(),
        restricted: false,
    })
    .into()
}

/// Who a page is made for.
#[derive(Clone, Copy)]
pub struct Viewer<'a> {
    pub account: &'a Account,
    pub permissions: &'a AccountPermissions,
}

/// Stores what surrounds the content of pages, and prepares it for visitors.
#[derive(Clone)]
pub struct Layout {
    pub(crate) db: PgPool,
    pub(crate) content: Arc<Content>,
    pub(crate) views: Views,
    pub(crate) media: MediaLibrary,
    pub block_types: Arc<PluginRegistry<dyn BlockType>>,
    /// The themes that the frontend has. Empty when it is not known, which
    /// accepts any.
    pub(crate) themes: Arc<Vec<String>>,
}

impl Layout {
    /// With the block types that come with the site. Modules add more with
    /// `with_block_types`; this is for tools and tests that do not use them.
    pub fn new(
        db: PgPool,
        content: Arc<Content>,
        views: Views,
        media: MediaLibrary,
    ) -> Result<Self> {
        let mut block_types = PluginRegistry::default();
        for block_type in block_types::built_in() {
            block_types.register(block_type)?;
        }
        Ok(Self::with_block_types(
            db,
            content,
            views,
            media,
            block_types,
        ))
    }

    pub fn with_block_types(
        db: PgPool,
        content: Arc<Content>,
        views: Views,
        media: MediaLibrary,
        block_types: PluginRegistry<dyn BlockType>,
    ) -> Self {
        Self {
            db,
            content,
            views,
            media,
            block_types: Arc::new(block_types),
            themes: Arc::default(),
        }
    }

    /// Limits the themes that the settings can choose.
    #[must_use]
    pub fn with_themes(mut self, themes: Vec<String>) -> Self {
        self.themes = Arc::new(themes);
        self
    }

    /// The themes that can be chosen. Empty when any can.
    pub fn themes(&self) -> &[String] {
        &self.themes
    }
}
