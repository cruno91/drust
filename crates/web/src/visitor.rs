use std::{collections::BTreeMap, sync::Arc};

use axum::{
    Json,
    http::{HeaderName, StatusCode, header},
    response::{Html, IntoResponse, Response},
};
use rustpal_auth::{
    ADMINISTER_PERMISSIONS, ADMINISTER_USERS, Account, AccountPermissions, PermissionId, User,
};
use rustpal_core::{CacheMetadata, Renderable};
use rustpal_entity::{ADMINISTER_CONTENT_TYPES, ADMINISTER_WORKFLOWS, can_manage_terms};
use rustpal_layout::{ADMINISTER_BLOCKS, ADMINISTER_MENUS, ADMINISTER_SITE, BuiltBlock, Site};
use rustpal_media::{ADMINISTER_IMAGE_STYLES, can_browse};
use rustpal_system::VIEW_SITE_REPORTS;
use rustpal_views::ADMINISTER_VIEWS;
use serde_json::{Value, json};

use crate::{Assets, Error, Result, renderer::Rendered};

pub(crate) const INERTIA: HeaderName = HeaderName::from_static("x-inertia");

/// Attached to HTML responses, so that the page can be rendered.
#[derive(Clone)]
pub(crate) struct PageData(pub Value);

/// Who is making the request, and how to answer them.
#[derive(Clone)]
pub(crate) struct Visitor {
    pub user: Option<User>,
    pub account: Account,
    pub permissions: AccountPermissions,
    pub assets: Arc<Assets>,
    pub url: String,
    pub site: Site,
    /// What surrounds the content. Administration pages have nothing.
    pub blocks: Option<Arc<(Vec<BuiltBlock>, CacheMetadata)>>,
    /// Type of the content that the page shows.
    pub content_type: Option<String>,
    /// Whether the page is already open in the browser and only needs new data.
    pub inertia: bool,
}

impl Visitor {
    pub fn require(&self, permission: &PermissionId) -> Result<()> {
        if self.permissions.has(permission) {
            Ok(())
        } else {
            Err(Error::Denied)
        }
    }

    pub fn page(&self, component: &str, props: Value) -> Response {
        self.respond(StatusCode::OK, component, props, &BTreeMap::new())
    }

    /// Shows a form again, with what is wrong with it.
    pub fn invalid(
        &self,
        component: &str,
        props: Value,
        errors: &BTreeMap<String, String>,
    ) -> Response {
        self.respond(StatusCode::UNPROCESSABLE_ENTITY, component, props, errors)
    }

    /// Shows a page that can be cached.
    pub fn show(&self, page: &impl Renderable) -> Result<Response> {
        let mut response = self.page(page.component(), page.props()?);
        let mut cache = page.cache_metadata().with_tag(Site::CACHE_TAG);
        if let Some(blocks) = &self.blocks {
            cache = cache.merge(blocks.1.clone());
        }
        response.extensions_mut().insert(cache);
        Ok(response)
    }

    pub fn respond(
        &self,
        status: StatusCode,
        component: &str,
        mut props: Value,
        errors: &BTreeMap<String, String>,
    ) -> Response {
        props["errors"] = json!(errors);
        props["site"] = json!({ "name": self.site.name });
        // Pages with blocks are the public ones.
        props["theme"] = json!(if self.blocks.is_some() {
            &self.site.theme
        } else {
            &self.site.admin_theme
        });
        props["blocks"] = json!(self.blocks.as_ref().map(|blocks| {
            let is_shown = |block: &&BuiltBlock| {
                let types = &block.content_types;
                types.is_empty()
                    || self
                        .content_type
                        .as_ref()
                        .is_some_and(|id| types.contains(id))
            };
            blocks.0.iter().filter(is_shown).collect::<Vec<_>>()
        }));
        props["user"] = json!(self.user.as_ref().map(|user| json!({
            "name": user.name,
            "canManageTypes": self.permissions.has(&ADMINISTER_CONTENT_TYPES),
            "canManageTerms": can_manage_terms(&self.permissions),
            "canManageViews": self.permissions.has(&ADMINISTER_VIEWS),
            "canBrowseMedia": can_browse(&self.permissions),
            "canManageImageStyles": self.permissions.has(&ADMINISTER_IMAGE_STYLES),
            "canManageWorkflows": self.permissions.has(&ADMINISTER_WORKFLOWS),
            "canManageMenus": self.permissions.has(&ADMINISTER_MENUS),
            "canManageBlocks": self.permissions.has(&ADMINISTER_BLOCKS),
            "canManageSite": self.permissions.has(&ADMINISTER_SITE),
            "canManagePermissions": self.permissions.has(&ADMINISTER_PERMISSIONS),
            "canManagePeople": self.permissions.has(&ADMINISTER_USERS),
            "canViewReports": self.permissions.has(&VIEW_SITE_REPORTS),
        })));
        let page = json!({
            "component": component,
            "props": props,
            "url": self.url,
            "version": self.assets.version(),
            "flash": {},
            "rescuedProps": [],
        });
        let headers = [
            (header::VARY, "X-Inertia"),
            (header::CACHE_CONTROL, "private, no-cache"),
        ];
        if self.inertia {
            (status, headers, [(INERTIA, "true")], Json(page)).into_response()
        } else {
            let html = Html(document(&page, &self.assets, None));
            let mut response = (status, headers, html).into_response();
            response.extensions_mut().insert(PageData(page));
            response
        }
    }
}

pub(crate) fn document(page: &Value, assets: &Assets, rendered: Option<&Rendered>) -> String {
    let (head, body) = match rendered {
        Some(rendered) => (rendered.head.concat(), rendered.body.clone()),
        None => {
            // Escaped so that content cannot close the script element.
            let page = page.to_string().replace('<', "\\u003c");
            let data =
                format!(r#"<script data-page="app" type="application/json">{page}</script>"#);
            (String::new(), format!(r#"{data}<div id="app"></div>"#))
        }
    };
    let styles: String = assets
        .styles
        .iter()
        .map(|file| format!(r#"<link rel="stylesheet" href="/{file}">"#))
        .collect();
    format!(
        r#"<!doctype html>
<html lang="en" data-theme="{theme}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
{styles}
<script type="module" src="/{script}"></script>
{head}
</head>
<body>
{body}
</body>
</html>"#,
        script = assets.script,
        theme = escape(page["props"]["theme"].as_str().unwrap_or("default")),
    )
}

/// For text in an attribute.
fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
