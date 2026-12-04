use std::sync::Arc;

use rustpal_auth::{Account, AccountPermissions, Permission, PermissionId};
use rustpal_entity::Content;
use rustpal_views::Views;
use sqlx::PgPool;

pub const ADMINISTER_MENUS: PermissionId = PermissionId::new("administer menus");

pub fn permissions() -> Vec<Permission> {
    [(ADMINISTER_MENUS, "Manage menus")]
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
}

impl Layout {
    pub fn new(db: PgPool, content: Arc<Content>, views: Views) -> Self {
        Self { db, content, views }
    }
}
