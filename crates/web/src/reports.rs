use axum::{
    Extension,
    extract::{Path, State},
    response::{IntoResponse, Redirect, Response},
};
use object_store::{ObjectStore, ObjectStoreExt, path};
use rustpal_system::{CheckResult, Severity, StatusCheck, VIEW_SITE_REPORTS};
use serde_json::json;

use crate::{App, Error, Result, visitor::Visitor};

/// Whether the site can store uploads: writes a small file and deletes it.
pub(crate) struct Uploads(pub std::sync::Arc<dyn ObjectStore>);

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

pub(crate) struct Rendering(pub Option<crate::Renderer>);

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
#[derive(Clone, Copy)]
pub(crate) struct Settings {
    pub secure_cookies: bool,
    pub behind_proxy: bool,
    pub secret_key: bool,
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
        let key = if self.secret_key {
            CheckResult::new("Secret key", Severity::Fine, "SECRET_KEY is set.")
        } else {
            CheckResult::new(
                "Secret key",
                Severity::Warning,
                "SECRET_KEY is not set, so two-factor login and single sign-on cannot be used. Make one with `openssl rand -base64 32`.",
            )
        };
        vec![cookies, proxy, key]
    }
}

async fn status_props(app: &App) -> Result<serde_json::Value> {
    Ok(json!({
        "checks": app.modules.status_checks().run().await,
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
