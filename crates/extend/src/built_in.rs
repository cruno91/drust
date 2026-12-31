//! The modules for the crates below this one. Each is the list of what its
//! crate offers, with the links that lead to its pages.

use std::sync::Arc;

use drust_auth::{ADMINISTER_PERMISSIONS, ADMINISTER_USERS, Permission};
use drust_core::FieldType;
use drust_entity::{
    ADMINISTER_CONTENT_TYPES, ADMINISTER_REDIRECTS, ADMINISTER_WORKFLOWS, can_manage_terms,
    workflow_permissions,
};
use drust_layout::{ADMINISTER_BLOCKS, ADMINISTER_MENUS, ADMINISTER_SITE, BlockType};
use drust_media::{ADMINISTER_IMAGE_STYLES, can_browse};
use drust_system::{LogFilter, ScheduledTask, StatusCheck, VIEW_SITE_REPORTS};
use drust_views::ADMINISTER_VIEWS;
use sqlx::PgPool;

use crate::{
    Access, AdminLink, LinkGroup, Module, Reply, Request, Requires, Route, RouteError,
    SiteDefinition,
};

/// Every module of the crates below this one.
pub fn all(db: &PgPool) -> Vec<Arc<dyn Module>> {
    vec![
        auth(),
        entity(),
        views(),
        media(),
        layout(),
        system(db),
        crate::webhooks(db),
    ]
}

/// Accounts, roles and permissions.
pub fn auth() -> Arc<dyn Module> {
    Arc::new(Auth)
}

/// Content, content types, taxonomy and workflows.
pub fn entity() -> Arc<dyn Module> {
    Arc::new(Entity)
}

pub fn views() -> Arc<dyn Module> {
    Arc::new(Views)
}

/// The media library and image styles.
pub fn media() -> Arc<dyn Module> {
    Arc::new(Media)
}

/// Menus, blocks and the settings of the site.
pub fn layout() -> Arc<dyn Module> {
    Arc::new(Layout)
}

/// Background work, the log and the status report.
pub fn system(db: &PgPool) -> Arc<dyn Module> {
    Arc::new(System(db.clone()))
}

// The weights keep the links of each group in the order they have always had.
fn link(label: &str, url: &str, weight: i32, requires: Requires, group: LinkGroup) -> AdminLink {
    AdminLink::with(label, url, requires)
        .weight(weight)
        .group(group)
}

struct Auth;

impl Module for Auth {
    fn id(&self) -> &str {
        "auth"
    }
    fn label(&self) -> &str {
        "People and permissions"
    }
    fn permissions(&self, _: &SiteDefinition) -> Vec<Permission> {
        drust_auth::permissions()
    }
    fn admin_links(&self) -> Vec<AdminLink> {
        vec![
            link(
                "People",
                "/admin/people",
                110,
                Requires::Permission(ADMINISTER_USERS),
                LinkGroup::People,
            ),
            link(
                "Permissions",
                "/admin/permissions",
                120,
                Requires::Permission(ADMINISTER_PERMISSIONS),
                LinkGroup::People,
            ),
        ]
    }
}

/// Whether the account can do anything with content besides reading what is
/// published. For everyone else the list of content would be empty.
fn works_with_content(permissions: &drust_auth::AccountPermissions) -> bool {
    permissions.has_any(|permission| {
        let id = permission.as_str();
        let of_a_type = ["create ", "edit ", "delete "]
            .iter()
            .any(|start| id.starts_with(start))
            && id.ends_with(" content");
        of_a_type
            || id.contains(" transition ")
            || id.starts_with("view any unpublished")
            || id.starts_with("view own unpublished")
            || id == "view all revisions"
            || id == "bypass node access"
    })
}

struct Entity;

impl Module for Entity {
    fn id(&self) -> &str {
        "entity"
    }
    fn label(&self) -> &str {
        "Content"
    }
    fn permissions(&self, site: &SiteDefinition) -> Vec<Permission> {
        let mut permissions = drust_entity::permissions(&site.types, &site.vocabularies);
        permissions.extend(workflow_permissions(&site.workflows));
        permissions
    }
    fn field_types(&self) -> Vec<Arc<dyn FieldType>> {
        drust_entity::built_in_field_types()
    }
    fn admin_links(&self) -> Vec<AdminLink> {
        vec![
            link(
                "Content",
                "/admin/content",
                10,
                Requires::Check(works_with_content),
                LinkGroup::Content,
            ),
            link(
                "Content types",
                "/admin/types",
                40,
                Requires::Permission(ADMINISTER_CONTENT_TYPES),
                LinkGroup::Structure,
            ),
            link(
                "Redirects",
                "/admin/config/redirects",
                55,
                Requires::Permission(ADMINISTER_REDIRECTS),
                LinkGroup::Configuration,
            ),
            link(
                "Workflows",
                "/admin/workflows",
                50,
                Requires::Permission(ADMINISTER_WORKFLOWS),
                LinkGroup::Structure,
            ),
            link(
                "Taxonomy",
                "/admin/taxonomy",
                60,
                Requires::Check(can_manage_terms),
                LinkGroup::Structure,
            ),
        ]
    }
}

struct Views;

impl Module for Views {
    fn id(&self) -> &str {
        "views"
    }
    fn label(&self) -> &str {
        "Views"
    }
    fn permissions(&self, _: &SiteDefinition) -> Vec<Permission> {
        drust_views::permissions()
    }
    fn admin_links(&self) -> Vec<AdminLink> {
        vec![link(
            "Views",
            "/admin/views",
            70,
            Requires::Permission(ADMINISTER_VIEWS),
            LinkGroup::Structure,
        )]
    }
}

struct Media;

impl Module for Media {
    fn id(&self) -> &str {
        "media"
    }
    fn label(&self) -> &str {
        "Media"
    }
    fn permissions(&self, _: &SiteDefinition) -> Vec<Permission> {
        drust_media::permissions()
    }
    fn admin_links(&self) -> Vec<AdminLink> {
        vec![
            link(
                "Media",
                "/admin/media",
                20,
                Requires::Check(can_browse),
                LinkGroup::Content,
            ),
            link(
                "Image styles",
                "/admin/media/styles",
                30,
                Requires::Permission(ADMINISTER_IMAGE_STYLES),
                LinkGroup::Configuration,
            ),
        ]
    }
}

struct Layout;

impl Module for Layout {
    fn id(&self) -> &str {
        "layout"
    }
    fn label(&self) -> &str {
        "Menus, blocks and settings"
    }
    fn permissions(&self, _: &SiteDefinition) -> Vec<Permission> {
        drust_layout::permissions()
    }
    fn block_types(&self) -> Vec<Arc<dyn BlockType>> {
        drust_layout::built_in_block_types()
    }
    fn admin_links(&self) -> Vec<AdminLink> {
        vec![
            link(
                "Menus",
                "/admin/menus",
                80,
                Requires::Permission(ADMINISTER_MENUS),
                LinkGroup::Structure,
            ),
            link(
                "Blocks",
                "/admin/blocks",
                90,
                Requires::Permission(ADMINISTER_BLOCKS),
                LinkGroup::Structure,
            ),
            link(
                "Settings",
                "/admin/site",
                100,
                Requires::Permission(ADMINISTER_SITE),
                LinkGroup::Configuration,
            ),
        ]
    }
}

struct System(PgPool);

impl Module for System {
    fn id(&self) -> &str {
        "system"
    }
    fn label(&self) -> &str {
        "Reports and background work"
    }
    fn permissions(&self, _: &SiteDefinition) -> Vec<Permission> {
        drust_system::permissions()
    }
    fn admin_links(&self) -> Vec<AdminLink> {
        vec![
            link(
                "Status",
                "/admin/reports/status",
                130,
                Requires::Permission(VIEW_SITE_REPORTS),
                LinkGroup::Reports,
            ),
            link(
                "Log",
                "/admin/reports/logs",
                140,
                Requires::Permission(VIEW_SITE_REPORTS),
                LinkGroup::Reports,
            ),
        ]
    }
    fn routes(&self) -> Vec<Route> {
        vec![Route::get(
            "/admin/reports/logs",
            Access::Permission(VIEW_SITE_REPORTS),
            logs,
        )]
    }
    fn status_checks(&self) -> Vec<Arc<dyn StatusCheck>> {
        drust_system::built_in_checks(&self.0)
    }
    fn scheduled_tasks(&self) -> Vec<Arc<dyn ScheduledTask>> {
        drust_system::built_in_tasks(&self.0)
    }
}

/// The site log, newest first.
async fn logs(request: Request) -> Result<Reply, RouteError> {
    let level = request
        .query
        .get("level")
        .filter(|level| ["error", "warn", "info"].contains(&level.as_str()))
        .cloned();
    let search = request
        .query
        .get("search")
        .filter(|search| !search.trim().is_empty())
        .cloned();
    let page = request
        .query
        .get("page")
        .and_then(|page| page.parse::<i64>().ok())
        .unwrap_or(1)
        .max(1);
    let filter = LogFilter {
        level: level.clone(),
        search: search.clone(),
        page,
    };
    let (entries, more) = drust_system::log_entries(&request.db, &filter).await?;
    Ok(Reply::page(
        "AdminLogs",
        serde_json::json!({
            "entries": entries,
            "level": level,
            "search": search,
            "page": page,
            "more": more,
        }),
    ))
}
