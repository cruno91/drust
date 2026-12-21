use axum::{
    Extension,
    extract::{Path, Query, State},
    response::{IntoResponse, Redirect, Response},
};
use object_store::{ObjectStore, ObjectStoreExt, path};
use rustpal_system::{
    CheckResult, LogFilter, Severity, StatusCheck, StatusChecks, VIEW_SITE_REPORTS,
};
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;

use crate::{App, Error, Result, visitor::Visitor};

#[derive(Deserialize)]
pub(crate) struct LogQuery {
    level: Option<String>,
    search: Option<String>,
    page: Option<i64>,
}

/// The site log, newest first.
pub(crate) async fn logs(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Query(query): Query<LogQuery>,
) -> Result<Response> {
    visitor.require(&VIEW_SITE_REPORTS)?;
    let level = query
        .level
        .filter(|level| ["error", "warn", "info"].contains(&level.as_str()));
    let search = query.search.filter(|search| !search.trim().is_empty());
    let page = query.page.unwrap_or(1).max(1);
    let filter = LogFilter {
        level: level.clone(),
        search: search.clone(),
        page,
    };
    let (entries, more) = rustpal_system::log_entries(&app.db, &filter).await?;
    Ok(visitor.page(
        "AdminLogs",
        json!({
            "entries": entries,
            "level": level,
            "search": search,
            "page": page,
            "more": more,
        }),
    ))
}

/// Whether the site can store uploads: writes a small file and deletes it.
struct Uploads(std::sync::Arc<dyn ObjectStore>);

#[async_trait::async_trait]
impl StatusCheck for Uploads {
    async fn check(&self) -> Vec<CheckResult> {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |time| time.as_nanos());
        let location = path::Path::from(format!(".status-check-{nonce}"));
        let written = self.0.put(&location, "ok".into()).await;
        let removed = self.0.delete(&location).await;
        vec![if written.is_ok() && removed.is_ok() {
            CheckResult::new("Uploads", Severity::Fine, "The uploads folder is writable.")
        } else {
            CheckResult::new(
                "Uploads",
                Severity::Problem,
                "The site cannot write to the uploads folder.",
            )
        }]
    }
}

struct Rendering(Option<crate::Renderer>);

#[async_trait::async_trait]
impl StatusCheck for Rendering {
    async fn check(&self) -> Vec<CheckResult> {
        let title = "Page rendering";
        vec![match &self.0 {
            None => CheckResult::new(
                title,
                Severity::Fine,
                "Not set up. Pages are drawn in the browser.",
            ),
            Some(renderer) if renderer.is_reachable().await => {
                CheckResult::new(title, Severity::Fine, "The render server answers.")
            }
            Some(_) => CheckResult::new(
                title,
                Severity::Problem,
                "The render server does not answer. Pages are drawn in the browser instead.",
            ),
        }]
    }
}

/// Settings that cannot fail but that people often get wrong.
struct Settings {
    secure_cookies: bool,
    behind_proxy: bool,
}

#[async_trait::async_trait]
impl StatusCheck for Settings {
    async fn check(&self) -> Vec<CheckResult> {
        let cookies = if self.secure_cookies {
            CheckResult::new(
                "Secure cookies",
                Severity::Fine,
                "Login cookies are only sent over HTTPS.",
            )
        } else {
            CheckResult::new(
                "Secure cookies",
                Severity::Warning,
                "Login cookies are also sent over plain HTTP. Only do this while developing.",
            )
        };
        let proxy = if self.behind_proxy {
            CheckResult::new(
                "Proxy",
                Severity::Fine,
                "The site trusts the proxy in front of it to say where visitors are.",
            )
        } else {
            CheckResult::new(
                "Proxy",
                Severity::Fine,
                "The site uses the address of each connection. If a proxy is in front of it, set BEHIND_PROXY.",
            )
        };
        vec![cookies, proxy]
    }
}

async fn status_props(app: &App) -> Result<serde_json::Value> {
    let checks = StatusChecks::new(&app.db)
        .with(Arc::new(Uploads(app.files.clone())))
        .with(Arc::new(Rendering(app.renderer.clone())))
        .with(Arc::new(Settings {
            secure_cookies: app.secure_cookies,
            behind_proxy: app.behind_proxy,
        }));
    Ok(json!({
        "checks": checks.run().await,
        "failedJobs": rustpal_system::failed_jobs(&app.db).await?,
    }))
}

pub(crate) async fn status(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
) -> Result<Response> {
    visitor.require(&VIEW_SITE_REPORTS)?;
    Ok(visitor.page("AdminStatus", status_props(&app).await?))
}

pub(crate) async fn retry_job(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path(id): Path<i64>,
) -> Result<Response> {
    visitor.require(&VIEW_SITE_REPORTS)?;
    if !rustpal_system::retry(&app.db, id).await? {
        return Err(Error::NotFound);
    }
    Ok(Redirect::to("/admin/reports/status").into_response())
}

pub(crate) async fn delete_job(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path(id): Path<i64>,
) -> Result<Response> {
    visitor.require(&VIEW_SITE_REPORTS)?;
    if !rustpal_system::delete_failed(&app.db, id).await? {
        return Err(Error::NotFound);
    }
    Ok(Redirect::to("/admin/reports/status").into_response())
}
