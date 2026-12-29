//! The search page, the job that rebuilds the index and its status check.

use std::{sync::Arc, time::Duration};

use async_trait::async_trait;
use rustpal_core::Plugin;
use rustpal_entity::{ACCESS_CONTENT, Content, REINDEX_JOB, SearchQuery};
use rustpal_extend::{Access, Reply, Request, Route, RouteError};
use rustpal_system::{
    CheckResult, JobError, JobHandler, ScheduledTask, Severity, StatusCheck, enqueue,
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::node::summary;

/// Longest text that is searched for.
const LONGEST_QUERY: usize = 200;

pub(crate) fn routes() -> Vec<Route> {
    vec![Route::get(
        "/search",
        Access::Permission(ACCESS_CONTENT),
        page,
    )]
}

/// Search results for `?q=&type=&page=`. Only published content is in the
/// index, so everyone who may see published content sees all results. The
/// page is not cached: there are as many pages as there are queries.
async fn page(request: Request) -> Result<Reply, RouteError> {
    let content = Content::new(request.db.clone())?;
    let types = content.types().await?;
    let text: String = request
        .query
        .get("q")
        .map(|text| text.trim().chars().take(LONGEST_QUERY).collect())
        .unwrap_or_default();
    // A type that does not exist is no limit.
    let kind = request
        .query
        .get("type")
        .filter(|kind| types.iter().any(|known| known.id == **kind))
        .cloned();
    let page = request
        .query
        .get("page")
        .and_then(|page| page.parse().ok())
        .unwrap_or(1);
    let query = SearchQuery {
        text: text.clone(),
        types: kind.iter().cloned().collect(),
        page,
    };
    let found = content.search_published(&query).await?;
    let results: Vec<Value> = found
        .hits
        .iter()
        .map(|hit| {
            let mut result = summary(&hit.node);
            result["snippet"] = json!(hit.snippet);
            result
        })
        .collect();
    let options: Vec<_> = types
        .iter()
        .map(|kind| json!({ "id": kind.id, "label": kind.label }))
        .collect();
    Ok(Reply::page(
        "Search",
        json!({
            "q": text,
            "type": kind,
            "types": options,
            "searched": !text.is_empty(),
            "results": results,
            "total": found.total,
            "page": found.page,
            "pages": found.pages,
        }),
    ))
}

/// The job that rebuilds the search index. It needs the field types of every
/// module, so it is made from `Modules::content` and not by a module.
pub fn reindex_job(content: Arc<Content>, db: PgPool) -> Arc<dyn JobHandler> {
    Arc::new(Reindex(content, db))
}

/// Indexes content in batches, so that no one job holds the queue for long.
struct Reindex(pub Arc<Content>, pub PgPool);

#[derive(Deserialize)]
struct After {
    after: i64,
}

impl Plugin for Reindex {
    fn id(&self) -> &str {
        REINDEX_JOB
    }
    fn label(&self) -> &str {
        "Rebuild the search index"
    }
}

#[async_trait]
impl JobHandler for Reindex {
    async fn run(&self, payload: Value) -> Result<(), JobError> {
        let After { after } = serde_json::from_value(payload)?;
        let failed = |error: rustpal_entity::Error| JobError::Failed(error.to_string());
        let next = self.0.reindex_batch(after).await.map_err(failed)?;
        if let Some(next) = next {
            let mut db = (self.1.acquire().await).map_err(|e| JobError::Failed(e.to_string()))?;
            enqueue(&mut db, REINDEX_JOB, &json!({ "after": next }), None)
                .await
                .map_err(|error| JobError::Failed(error.to_string()))?;
        }
        Ok(())
    }
}

/// Whether everything that is published can be found.
pub(crate) struct SearchIndex(pub PgPool);

#[async_trait]
impl StatusCheck for SearchIndex {
    async fn check(&self) -> Vec<CheckResult> {
        let title = "Search";
        let counts = rustpal_entity::search_counts(&self.0).await;
        vec![match counts {
            Err(_) => {
                CheckResult::new(title, Severity::Problem, "The search index cannot be read.")
            }
            Ok((published, indexed)) if published == indexed => CheckResult::new(
                title,
                Severity::Fine,
                format!("All {published} published pages can be found."),
            ),
            Ok((published, indexed)) => CheckResult::new(
                title,
                Severity::Warning,
                format!(
                    "{indexed} of {published} published pages can be found. The rest are being indexed in the background."
                ),
            ),
        }]
    }
}

/// Starts a rebuild when published content cannot be found, such as content
/// from before the index existed. It runs when the server starts, and then
/// every hour, which also repairs an index that something else left behind.
pub(crate) struct QueueReindex(pub PgPool);

#[async_trait]
impl ScheduledTask for QueueReindex {
    fn name(&self) -> &str {
        "queue the search index"
    }

    fn every(&self) -> Duration {
        Duration::from_secs(60 * 60)
    }

    async fn run(&self) -> rustpal_system::Result<()> {
        let (published, indexed) = rustpal_entity::search_counts(&self.0)
            .await
            .map_err(listener)?;
        if published != indexed {
            let mut db = self.0.acquire().await?;
            rustpal_entity::enqueue_reindex(&mut db)
                .await
                .map_err(listener)?;
        }
        Ok(())
    }
}

fn listener(error: rustpal_entity::Error) -> rustpal_system::Error {
    rustpal_core::Error::Listener(Box::new(error)).into()
}
