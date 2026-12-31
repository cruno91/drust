use axum::{
    Extension,
    extract::{Path, State},
    response::{IntoResponse, Redirect, Response},
};
use drust_system::{CheckResult, JobDescription, Severity, StatusCheck, VIEW_SITE_REPORTS};
use object_store::{ObjectStore, ObjectStoreExt, path};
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
        // The reason goes to the log, which only administrators read.
        let fine = written.is_ok() && removed.is_ok();
        for error in [written.err(), removed.err()].into_iter().flatten() {
            tracing::warn!("The file storage did not accept a test file: {error}");
        }
        vec![if fine {
            CheckResult::new("Uploads", Severity::Fine, "The file storage is writable.")
        } else {
            CheckResult::new(
                "Uploads",
                Severity::Problem,
                "The site cannot write to its file storage. The log says why.",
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
        vec![cookies, proxy]
    }
}

/// How a job is shown. Jobs of a kind that no handler knows are shown by kind.
fn describe_job(app: &App, job: &drust_system::JobSummary) -> JobDescription {
    app.modules
        .job_handlers()
        .iter()
        .find(|handler| handler.id() == job.kind)
        .and_then(|handler| handler.summarize(&job.payload))
        .unwrap_or_else(|| JobDescription {
            label: job.kind.clone(),
            details: Vec::new(),
            retryable: true,
        })
}

/// The lines of the modules, and whether the database needs an upgrade, which
/// needs every module and so cannot be one of theirs. That line goes right
/// after the one about the database itself.
async fn status_results(app: &App) -> Vec<CheckResult> {
    let upgrade = drust_upgrade::Upgrade::new(
        app.db.clone(),
        (*app.modules).clone(),
        env!("CARGO_PKG_VERSION"),
    );
    let mut results = app.modules.status_checks().run().await;
    let updates = drust_upgrade::PendingCheck::new(upgrade).check().await;
    let at = results
        .iter()
        .position(|line| line.title == drust_system::DATABASE_TITLE)
        .map_or(results.len(), |at| at + 1);
    results.splice(at..at, updates);
    results
}

async fn status_props(app: &App) -> Result<serde_json::Value> {
    let jobs: Vec<_> = drust_system::failed_jobs(&app.db)
        .await?
        .iter()
        .map(|job| {
            let description = describe_job(app, job);
            json!({
                "id": job.id,
                "attempts": job.attempts,
                "last_error": job.last_error,
                "label": description.label,
                "details": description.details,
                "retryable": description.retryable,
            })
        })
        .collect();
    Ok(json!({
        "checks": status_results(app).await,
        "failedJobs": jobs,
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
    let job = drust_system::failed_job(&app.db, id)
        .await?
        .ok_or(Error::NotFound)?;
    if !describe_job(&app, &job).retryable {
        return Err(Error::NotRetryable);
    }
    if !drust_system::retry(&app.db, id).await? {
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
    if !drust_system::delete_failed(&app.db, id).await? {
        return Err(Error::NotFound);
    }
    Ok(Redirect::to("/admin/reports/status").into_response())
}
