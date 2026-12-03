use std::{collections::BTreeMap, sync::Arc};

use axum::{
    Json,
    http::{HeaderName, StatusCode, header},
    response::{Html, IntoResponse, Response},
};
use rustpal_auth::{
    ADMINISTER_PERMISSIONS, ADMINISTER_USERS, Account, AccountPermissions, PermissionId, User,
};
use rustpal_core::Renderable;
use rustpal_entity::ADMINISTER_CONTENT_TYPES;
use serde_json::{Value, json};

use crate::{Assets, Error, Result};

pub(crate) const INERTIA: HeaderName = HeaderName::from_static("x-inertia");

/// Who is making the request, and how to answer them.
#[derive(Clone)]
pub(crate) struct Visitor {
    pub user: Option<User>,
    pub account: Account,
    pub permissions: AccountPermissions,
    pub assets: Arc<Assets>,
    pub url: String,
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
        response.extensions_mut().insert(page.cache_metadata());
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
        props["user"] = json!(self.user.as_ref().map(|user| json!({
            "name": user.name,
            "canManageTypes": self.permissions.has(&ADMINISTER_CONTENT_TYPES),
            "canManagePermissions": self.permissions.has(&ADMINISTER_PERMISSIONS),
            "canManagePeople": self.permissions.has(&ADMINISTER_USERS),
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
            (status, headers, Html(document(&page, &self.assets))).into_response()
        }
    }
}

fn document(page: &Value, assets: &Assets) -> String {
    // Escaped so that content cannot close the script element.
    let page = page.to_string().replace('<', "\\u003c");
    let styles: String = assets
        .styles
        .iter()
        .map(|file| format!(r#"<link rel="stylesheet" href="/{file}">"#))
        .collect();
    format!(
        r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
{styles}
<script type="module" src="/{script}"></script>
</head>
<body>
<script data-page="app" type="application/json">{page}</script>
<div id="app"></div>
</body>
</html>"#,
        script = assets.script,
    )
}
