//! Previews of content that is not published, and changes that are planned.

use std::collections::BTreeMap;

use axum::{
    Json,
    extract::{Path, State, rejection::JsonRejection},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use rustpal_entity::{Error as EntityError, Node, Operation, Schedule};
use serde::Deserialize;
use serde_json::{Value, json};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

use crate::{
    Api, BASE_PATH,
    caller::Caller,
    content::{load, respond},
    include::Options,
    problem::{Problem, Result},
};

/// The newest version of content, for whoever holds the link that an editor
/// made. The token is the only access: unknown, expired and stopped links all
/// give the same 404. The answer is never kept by caches.
pub(crate) async fn preview(State(api): State<Api>, Path(token): Path<String>) -> Result<Response> {
    let node = api
        .content
        .preview(&token)
        .await?
        .ok_or_else(Problem::not_found)?;
    let content_type = api.content.content_type(&node.content_type).await?;
    let mut response = respond(&api, &content_type, node, &Options::default(), vec![]).await?;
    let headers = response.headers_mut();
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    headers.insert(
        "x-robots-tag",
        HeaderValue::from_static("noindex, nofollow"),
    );
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    headers.remove(header::ETAG);
    Ok(response)
}

/// A planned change as clients see it.
pub(crate) fn represent(schedule: &Schedule) -> Value {
    let run_at = OffsetDateTime::from_unix_timestamp(schedule.run_at)
        .ok()
        .and_then(|at| at.format(&Rfc3339).ok());
    json!({
        "id": schedule.id,
        "transition": schedule.transition,
        "label": schedule.label,
        "run_at": run_at,
        "version": format!("\"{}\"", schedule.revision),
        "state": schedule.state.as_str(),
        "outcome": schedule.outcome,
    })
}

/// The planned changes of a node, for those who may change it.
pub(crate) async fn schedules_for(
    api: &Api,
    caller: &Caller,
    node: &Node,
) -> Result<Option<Vec<Value>>> {
    if !node
        .access(Operation::Update, &caller.account, &caller.permissions)
        .is_allowed()
    {
        return Ok(None);
    }
    let found = api.content.schedules(node).await?;
    Ok(Some(found.iter().map(represent).collect()))
}

#[derive(Deserialize)]
pub(crate) struct NewSchedule {
    transition: String,
    /// RFC 3339, with the offset.
    run_at: String,
}

fn invalid(name: &str, detail: &str) -> Problem {
    Problem::invalid(BTreeMap::from([(name.to_owned(), detail.to_owned())]))
}

pub(crate) async fn create_schedule(
    State(api): State<Api>,
    caller: Caller,
    Path((content_type, id)): Path<(String, String)>,
    headers: HeaderMap,
    body: Result<Json<NewSchedule>, JsonRejection>,
) -> Result<Response> {
    caller.require_write()?;
    let node = load(&api, &content_type, &id).await?;
    if !node
        .access(Operation::Update, &caller.account, &caller.permissions)
        .is_allowed()
    {
        return Err(caller.denied());
    }
    let Some(expected) = headers.get(header::IF_MATCH) else {
        let detail = "Send the ETag of the version you are scheduling as If-Match.";
        return Err(Problem::new(StatusCode::PRECONDITION_REQUIRED, detail));
    };
    let Json(body) = body?;
    let Ok(run_at) = OffsetDateTime::parse(&body.run_at, &Rfc3339) else {
        return Err(invalid(
            "run_at",
            "Send a time like 2030-03-01T09:00:00+01:00, with the offset or Z.",
        ));
    };
    // `*` means the newest version, as for changing content.
    let latest = api.content.latest(node.clone()).await?;
    let revision = if expected.as_bytes() == b"*" {
        latest.revision
    } else {
        let text = expected
            .to_str()
            .unwrap_or_default()
            .trim()
            .trim_matches('"');
        text.parse::<i64>().ok()
    };
    let Some(revision) = revision else {
        return Err(Problem::outdated());
    };
    let made = api
        .content
        .schedule(
            &node,
            revision,
            &body.transition,
            run_at.unix_timestamp(),
            &caller.account,
            &caller.permissions,
        )
        .await;
    let schedule = match made {
        Ok(schedule) => schedule,
        Err(EntityError::Invalid(mut errors)) => {
            if let Some(message) = errors.remove("runAt") {
                errors.insert("run_at".to_owned(), message);
            }
            return Err(Problem::invalid(errors));
        }
        Err(other) => return Err(other.into()),
    };
    let found = api.content.schedules(&node).await?;
    let item = found
        .iter()
        .find(|found| found.id == schedule)
        .map(represent)
        .unwrap_or(Value::Null);
    tracing::info!(
        target: "audit",
        user = caller.account.id().map(|id| id.0),
        node = %id,
        schedule,
        "change scheduled through the API"
    );
    let location = format!("{BASE_PATH}/content/{content_type}/{id}/schedule/{schedule}");
    Ok((
        StatusCode::CREATED,
        [(header::LOCATION, location)],
        Json(item),
    )
        .into_response())
}

pub(crate) async fn cancel_schedule(
    State(api): State<Api>,
    caller: Caller,
    Path((content_type, id, schedule)): Path<(String, String, String)>,
) -> Result<StatusCode> {
    caller.require_write()?;
    let node = load(&api, &content_type, &id).await?;
    if !node
        .access(Operation::Update, &caller.account, &caller.permissions)
        .is_allowed()
    {
        return Err(caller.denied());
    }
    let schedule: i64 = schedule.parse().map_err(|_| Problem::not_found())?;
    api.content
        .unschedule(&node, schedule, &caller.account, &caller.permissions)
        .await?;
    tracing::info!(
        target: "audit",
        user = caller.account.id().map(|id| id.0),
        node = %id,
        schedule,
        "scheduled change cancelled through the API"
    );
    Ok(StatusCode::NO_CONTENT)
}
