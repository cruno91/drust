use std::collections::BTreeMap;

use axum::{
    Json,
    extract::{Path, State, rejection::JsonRejection},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use rustpal_core::{EntityId, FieldValue, LinkValue, MetaValue};
use rustpal_entity::{ContentType, FieldDefinition, Node, Operation, State as ContentState};
use serde_json::{Map, Value};

use crate::{
    Api, BASE_PATH,
    caller::Caller,
    content::{load, local_id, respond_with},
    include::Options,
    problem::{Problem, Result},
};

/// Parts of content that the API returns but that cannot be changed. Clients
/// may send them back.
const READ_ONLY: [&str; 7] = [
    "id",
    "type",
    "url",
    "created_at",
    "updated_at",
    "schedules",
    "meta",
];

const IMAGE_ID: &str = "data-media=\"";

pub(crate) async fn create(
    State(api): State<Api>,
    caller: Caller,
    Path(content_type): Path<String>,
    body: Result<Json<Map<String, Value>>, JsonRejection>,
) -> Result<Response> {
    caller.require_write()?;
    let content_type = api.content.content_type(&content_type).await?;
    if !content_type.create_access(&caller.permissions).is_allowed() {
        return Err(caller.denied());
    }
    let Json(changes) = body?;
    let mut node = Node::new(content_type.id.clone(), caller.account.id());
    apply(&api, &content_type, &mut node, changes).await?;
    let id = save(&api, &caller, node).await?;
    let response = saved(&api, &caller, &content_type, id).await?;
    let uuid = crate::content::uuid(&api.db, id).await?;
    let location = format!("{BASE_PATH}/content/{}/{uuid}", content_type.id);
    Ok((
        StatusCode::CREATED,
        [(header::LOCATION, location)],
        response,
    )
        .into_response())
}

/// Changes the parts that are sent, as in RFC 7396.
pub(crate) async fn update(
    State(api): State<Api>,
    caller: Caller,
    Path((content_type, id)): Path<(String, String)>,
    headers: HeaderMap,
    body: Result<Json<Map<String, Value>>, JsonRejection>,
) -> Result<Response> {
    caller.require_write()?;
    let node = load(&api, &content_type, &id).await?;
    if !node
        .access(Operation::Update, &caller.account, &caller.permissions)
        .is_allowed()
    {
        return Err(caller.denied());
    }
    let (content_type, mut node) = api.content.version_to_edit(node).await?;
    let Some(expected) = headers.get(header::IF_MATCH) else {
        let detail = "Send the ETag of the version you are changing as If-Match.";
        return Err(Problem::new(StatusCode::PRECONDITION_REQUIRED, detail));
    };
    check_version(&node, expected)?;
    let Json(changes) = body?;
    api.content.fit(&content_type, &mut node.fields).await?;
    apply(&api, &content_type, &mut node, changes).await?;
    let id = save(&api, &caller, node).await?;
    saved(&api, &caller, &content_type, id).await
}

pub(crate) async fn delete(
    State(api): State<Api>,
    caller: Caller,
    Path((content_type, id)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<StatusCode> {
    caller.require_write()?;
    let node = load(&api, &content_type, &id).await?;
    if !node
        .access(Operation::Delete, &caller.account, &caller.permissions)
        .is_allowed()
    {
        return Err(caller.denied());
    }
    if let Some(expected) = headers.get(header::IF_MATCH) {
        let (_, latest) = api.content.version_to_edit(node.clone()).await?;
        check_version(&latest, expected)?;
    }
    api.content.delete_as(&node, caller.account.id()).await?;
    tracing::info!(
        target: "audit",
        user = caller.account.id().map(|id| id.0),
        node = %id,
        "content deleted through the API"
    );
    Ok(StatusCode::NO_CONTENT)
}

fn check_version(node: &Node, expected: &header::HeaderValue) -> Result<()> {
    let version = crate::content::etag(node);
    if expected.as_bytes() == version.as_bytes() || expected.as_bytes() == b"*" {
        return Ok(());
    }
    Err(Problem::outdated())
}

async fn save(api: &Api, caller: &Caller, node: Node) -> Result<EntityId> {
    let before = node.clone();
    let saved = api
        .content
        .save_as(node, &caller.account, &caller.permissions, "")
        .await;
    match saved {
        Err(rustpal_entity::Error::Denied) => {
            let options = allowed_states(api, caller, &before).await?;
            let detail = if options.is_empty() {
                "You may not change the state of this content.".to_owned()
            } else {
                format!(
                    "You may not give this content the state `{}`. Send one of: {}.",
                    before.state,
                    options.join(", ")
                )
            };
            Err(Problem::new(StatusCode::FORBIDDEN, detail))
        }
        saved => Ok(saved?),
    }
}

/// The states that the caller may give the node, from where it is now.
async fn allowed_states(api: &Api, caller: &Caller, node: &Node) -> Result<Vec<String>> {
    let content_type = api.content.content_type(&node.content_type).await?;
    let Some(workflow) = api.content.workflow_of(&content_type).await? else {
        return Ok(vec![]);
    };
    let from = api.content.states_to_leave(node, &workflow).await?;
    let mut states: Vec<String> = Vec::new();
    for transition in workflow.usable(&from, &caller.permissions) {
        if !states.contains(&transition.to) {
            states.push(transition.to.clone());
        }
    }
    Ok(states)
}

/// The version that was just saved, which can be a draft beside the live one.
async fn saved(
    api: &Api,
    caller: &Caller,
    content_type: &ContentType,
    id: EntityId,
) -> Result<Response> {
    let node = api.content.load(id).await?.ok_or_else(Problem::not_found)?;
    let node = api.content.latest(node).await?;
    // The same as reading it, so that clients can compare the two.
    let schedules = crate::editorial::schedules_for(api, caller, &node).await?;
    respond_with(
        api,
        content_type,
        node,
        &Options::default(),
        vec![],
        schedules,
    )
    .await
}

async fn apply(
    api: &Api,
    content_type: &ContentType,
    node: &mut Node,
    changes: Map<String, Value>,
) -> Result<()> {
    let mut errors = BTreeMap::new();
    let states = match api.content.workflow_of(content_type).await? {
        Some(workflow) => workflow.states.into_iter().map(|state| state.id).collect(),
        None => vec!["draft".to_owned(), "published".to_owned()],
    };
    for (name, value) in changes {
        let wrong = match (name.as_str(), value) {
            ("title", Value::String(title)) => {
                node.title = title;
                None
            }
            ("title", _) => Some("Send text."),
            ("path", Value::Null) => {
                node.alias = None;
                None
            }
            ("path", Value::String(path)) => {
                node.alias = Some(path);
                None
            }
            ("path", _) => Some("Send text or null."),
            ("state", Value::String(state)) if states.contains(&state) => {
                node.state = ContentState::new(state);
                None
            }
            ("state", _) => {
                let message = format!("Send one of: {}.", states.join(", "));
                errors.insert(name, message);
                continue;
            }
            ("fields", Value::Object(fields)) => {
                apply_fields(api, content_type, node, fields, &mut errors).await?;
                None
            }
            ("fields", _) => Some("Send an object."),
            (name, _) if READ_ONLY.contains(&name) => None,
            _ => Some("This does not exist."),
        };
        if let Some(error) = wrong {
            errors.insert(name, error.to_owned());
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(Problem::invalid(errors))
    }
}

async fn apply_fields(
    api: &Api,
    content_type: &ContentType,
    node: &mut Node,
    changes: Map<String, Value>,
    errors: &mut BTreeMap<String, String>,
) -> Result<()> {
    for (name, value) in changes {
        let mut fail = |error: &str| errors.insert(format!("fields.{name}"), error.to_owned());
        let Some(field) = content_type.fields.iter().find(|field| field.name == name) else {
            fail("This field does not exist.");
            continue;
        };
        let values = match value {
            Value::Null => vec![],
            Value::Array(values) if field.multiple => values,
            _ if field.multiple => {
                fail("Send an array.");
                continue;
            }
            value => vec![value],
        };
        let mut parsed = Vec::new();
        for value in values {
            match parse(api, field, value).await? {
                Some(value) => parsed.push(value),
                None => drop(fail(
                    "This has the wrong type, or refers to something missing.",
                )),
            }
        }
        node.fields.insert(name, parsed);
    }
    Ok(())
}

pub(crate) async fn parse(
    api: &Api,
    field: &FieldDefinition,
    value: Value,
) -> Result<Option<FieldValue>> {
    Ok(match (field.field_type.as_str(), value) {
        ("term" | "media" | "content", Value::String(uuid)) => {
            find(api, &uuid).await?.map(FieldValue::Ref)
        }
        ("term" | "media" | "content", _) => None,
        ("date", Value::String(date)) => Some(FieldValue::Date(date)),
        ("date_time", Value::String(time)) => Some(FieldValue::DateTime(time)),
        ("date" | "date_time", _) => None,
        ("link", Value::Object(link)) => parse_link(link),
        ("link", _) => None,
        ("meta", value) => serde_json::from_value::<MetaValue>(value)
            .ok()
            .map(FieldValue::Meta),
        ("decimal", Value::Number(number)) => number.as_f64().map(FieldValue::Float),
        ("decimal", _) => None,
        ("rich_text", Value::String(html)) => {
            Some(FieldValue::Html(find_images(api, &html).await?.into()))
        }
        ("rich_text", _) => None,
        (_, Value::String(text)) => Some(FieldValue::Text(text)),
        (_, Value::Bool(yes)) => Some(FieldValue::Bool(yes)),
        (_, Value::Number(number)) => match number.as_i64() {
            Some(number) => Some(FieldValue::Int(number)),
            None => number.as_f64().map(FieldValue::Float),
        },
        _ => None,
    })
}

/// A link needs a `url`. Its `title` is optional.
fn parse_link(link: Map<String, Value>) -> Option<FieldValue> {
    let text = |name: &str| match link.get(name) {
        Some(Value::String(text)) => Some(text.clone()),
        Some(Value::Null) | None => Some(String::new()),
        _ => None,
    };
    let known = link.keys().all(|key| key == "url" || key == "title");
    let (url, title) = (text("url")?, text("title")?);
    known.then_some(FieldValue::Link(LinkValue { url, title }))
}

async fn find(api: &Api, uuid: &str) -> Result<Option<EntityId>> {
    match local_id(&api.db, uuid).await {
        Ok(id) => Ok(Some(id)),
        Err(problem) if problem.is_not_found() => Ok(None),
        Err(problem) => Err(problem),
    }
}

/// Replaces the UUIDs of images with their IDs on this site. Everything else
/// about the HTML is cleaned afterwards.
async fn find_images(api: &Api, html: &str) -> Result<String> {
    let mut parts = html.split(IMAGE_ID);
    let mut found = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        found.push_str(IMAGE_ID);
        match part.split_once('"') {
            Some((uuid, rest)) => {
                if let Some(id) = find(api, uuid).await? {
                    found.push_str(&id.to_string());
                }
                found.push('"');
                found.push_str(rest);
            }
            None => found.push_str(part),
        }
    }
    Ok(found)
}
