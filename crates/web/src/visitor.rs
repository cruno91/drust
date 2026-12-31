use std::{collections::BTreeMap, sync::Arc};

use axum::{
    Json,
    http::{HeaderName, StatusCode, header},
    response::{Html, IntoResponse, Response},
};
use drust_auth::{Account, AccountPermissions, PermissionId, User};
use drust_core::{CacheMetadata, Renderable};
use drust_entity::Head;
use drust_extend::Modules;
use drust_layout::{BuiltBlock, Site};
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
    /// Where the links in the administration bar come from.
    pub modules: Arc<Modules>,
    pub url: String,
    pub site: Site,
    /// What surrounds the content. Administration pages have nothing.
    pub blocks: Option<Arc<(Vec<BuiltBlock>, CacheMetadata)>>,
    /// Type of the content that the page shows.
    pub content_type: Option<String>,
    /// What search engines and social sites are told about the page.
    pub head: Option<Arc<Head>>,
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
        Ok(self.show_cached(page.component(), page.props()?, page.cache_metadata()))
    }

    /// Like `show`, for a page that is not a `Renderable`.
    pub fn show_cached(&self, component: &str, props: Value, cache: CacheMetadata) -> Response {
        let mut response = self.page(component, props);
        let mut cache = cache.with_tag(Site::CACHE_TAG);
        if let Some(blocks) = &self.blocks {
            cache = cache.merge(blocks.1.clone());
        }
        response.extensions_mut().insert(cache);
        response
    }

    /// Shows a page with something that must not be kept: the browser does not
    /// store the answer, and keeps the page in its history encrypted, with a
    /// key that the page throws away (`router.clearHistory()`). Where the
    /// browser cannot encrypt (plain HTTP), the frontend keeps the page out of
    /// the history instead (`frontend/src/lib/sensitiveHistory.ts`).
    pub fn sensitive(&self, component: &str, props: Value) -> Response {
        self.respond_with(StatusCode::OK, component, props, &BTreeMap::new(), true)
    }

    pub fn respond(
        &self,
        status: StatusCode,
        component: &str,
        props: Value,
        errors: &BTreeMap<String, String>,
    ) -> Response {
        self.respond_with(status, component, props, errors, false)
    }

    fn respond_with(
        &self,
        status: StatusCode,
        component: &str,
        mut props: Value,
        errors: &BTreeMap<String, String>,
        sensitive: bool,
    ) -> Response {
        props["errors"] = json!(errors);
        // For the browser, which changes the tags when it opens another page.
        props["head"] = json!(self.head.as_deref().map(crate::seo::head_json));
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
            "adminLinks": self.modules.admin_links(&self.permissions),
        })));
        let page = json!({
            "component": component,
            "props": props,
            "head": self.head.as_deref().map(crate::seo::head_json),
            "url": self.url,
            "version": self.assets.version(),
            "flash": {},
            "rescuedProps": [],
            "encryptHistory": sensitive,
        });
        let headers = [
            (header::VARY, "X-Inertia"),
            (
                header::CACHE_CONTROL,
                if sensitive {
                    "no-store"
                } else {
                    "private, no-cache"
                },
            ),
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
    // The tags are written by the server, so crawlers that do not run scripts
    // get them too. The one title that the render server made is dropped.
    let head = match page.get("head").filter(|head| head.is_object()) {
        Some(tags) => format!("{}{}", crate::seo::head_tags(tags), without_title(&head)),
        None => head,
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

/// The head from the render server, without its `<title>`.
fn without_title(head: &str) -> String {
    match (head.find("<title"), head.find("</title>")) {
        (Some(start), Some(end)) if start < end => {
            format!("{}{}", &head[..start], &head[end + "</title>".len()..])
        }
        _ => head.to_owned(),
    }
}

/// For text in an attribute.
fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
