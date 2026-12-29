use std::collections::HashMap;

use axum::{
    Json,
    extract::{Path, Query, State, rejection::QueryRejection},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use rustpal_core::{EntityId, FieldValue};
use rustpal_entity::{
    ACCESS_CONTENT, ContentType, LANGCODE, Node, Operation, State as ContentState, Workflow,
    referenced_ids,
};
use rustpal_media::Media;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use sqlx::PgPool;

use crate::{
    Api,
    caller::Caller,
    problem::{Problem, Result},
};

const DEFAULT_LIMIT: u32 = 20;
pub(crate) const MAX_LIMIT: u32 = 100;

/// Which part of a list to return.
#[derive(Deserialize)]
pub(crate) struct Page {
    limit: Option<u32>,
    /// From `next_cursor` of the part before.
    cursor: Option<i64>,
}

impl Page {
    pub fn limit(&self) -> Result<usize> {
        match self.limit.unwrap_or(DEFAULT_LIMIT) {
            limit @ 1..=MAX_LIMIT => Ok(limit as usize),
            _ => Err(Problem::new(
                StatusCode::BAD_REQUEST,
                format!("The limit must be a whole number from 1 to {MAX_LIMIT}."),
            )),
        }
    }

    pub fn cursor(&self) -> Option<i64> {
        self.cursor
    }
}

/// Cuts a list, with one item too many if there is more, to the limit. Returns
/// the cursor for the rest.
pub(crate) fn cut<T>(items: &mut Vec<T>, limit: usize, id: impl Fn(&T) -> i64) -> Option<String> {
    let has_more = items.len() > limit;
    items.truncate(limit);
    items
        .last()
        .filter(|_| has_more)
        .map(|item| id(item).to_string())
}

#[derive(Deserialize)]
pub(crate) struct Filter {
    #[serde(default = "published")]
    state: ContentState,
}

fn published() -> ContentState {
    ContentState::published()
}

pub(crate) async fn list(
    State(api): State<Api>,
    caller: Caller,
    Path(content_type): Path<String>,
    page: Result<Query<Page>, QueryRejection>,
    filter: Result<Query<Filter>, QueryRejection>,
) -> Result<Json<Value>> {
    caller.require(&ACCESS_CONTENT)?;
    let content_type = api.content.content_type(&content_type).await?;
    let (Query(page), Query(filter)) = (page?, filter?);
    let limit = page.limit()?;
    let mut ids = sqlx::query_scalar!(
        "SELECT entity.id FROM entity
        JOIN revision_translation ON revision_id = current_revision AND langcode = $1
        WHERE entity_type = 'node' AND bundle = $2 AND state = $3
            AND ($4::bigint IS NULL OR entity.id < $4)
        ORDER BY entity.id DESC LIMIT $5",
        LANGCODE,
        content_type.id,
        &filter.state as &ContentState,
        page.cursor(),
        limit as i64 + 1
    )
    .fetch_all(&api.db)
    .await?;
    let next_cursor = cut(&mut ids, limit, |id| *id);
    let mut nodes = api.content.load_many(&ids).await?;
    let workflow = api.content.workflow_of(&content_type).await?;
    nodes.retain(|node| can_view(&caller, node, workflow.as_ref()));
    let data = represent(&api, &content_type, nodes).await?;
    Ok(Json(json!({ "data": data, "next_cursor": next_cursor })))
}

/// `workflow` is that of the node's content type: whoever holds a transition
/// out of the node's state may view it.
fn can_view(caller: &Caller, node: &Node, workflow: Option<&Workflow>) -> bool {
    node.access_in(
        Operation::View,
        &caller.account,
        &caller.permissions,
        workflow,
    )
    .is_allowed()
}

#[derive(Deserialize)]
pub(crate) struct Version {
    #[serde(default)]
    version: WhichVersion,
}

#[derive(Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum WhichVersion {
    #[default]
    Live,
    /// Can be a draft that waits beside the live one.
    Latest,
}

pub(crate) async fn show(
    State(api): State<Api>,
    caller: Caller,
    Path((content_type, id)): Path<(String, String)>,
    version: Result<Query<Version>, QueryRejection>,
) -> Result<Response> {
    let mut node = load(&api, &content_type, &id).await?;
    if version?.version == WhichVersion::Latest {
        node = api.content.latest(node).await?;
    }
    let content_type = api.content.content_type(&content_type).await?;
    let workflow = api.content.workflow_of(&content_type).await?;
    if !can_view(&caller, &node, workflow.as_ref()) {
        return Err(caller.denied());
    }
    respond(&api, &content_type, node).await
}

pub(crate) async fn load(api: &Api, content_type: &str, uuid: &str) -> Result<Node> {
    let id = local_id(&api.db, uuid).await?;
    let node = api.content.load(id).await?;
    node.filter(|node| node.content_type == content_type)
        .ok_or_else(Problem::not_found)
}

/// Identifies a version of a node.
pub(crate) fn etag(node: &Node) -> String {
    format!("\"{}\"", node.revision.unwrap_or_default())
}

/// One node, with the version to send back when changing it.
pub(crate) async fn respond(api: &Api, content_type: &ContentType, node: Node) -> Result<Response> {
    let version = etag(&node);
    let mut data = represent(api, content_type, vec![node]).await?;
    let headers = [
        (header::ETAG, version),
        (header::CACHE_CONTROL, "no-cache".to_owned()),
    ];
    Ok((headers, Json(data.pop())).into_response())
}

/// The ID on this site of something that the API refers to by UUID.
pub(crate) async fn local_id(db: &PgPool, uuid: &str) -> Result<EntityId> {
    let is_uuid = uuid.len() == 36
        && uuid.char_indices().all(|(index, c)| match index {
            8 | 13 | 18 | 23 => c == '-',
            _ => c.is_ascii_hexdigit(),
        });
    if !is_uuid {
        return Err(Problem::not_found());
    }
    let id = sqlx::query_scalar!("SELECT id FROM entity WHERE uuid = $1::text::uuid", uuid)
        .fetch_optional(db)
        .await?;
    id.map(EntityId).ok_or_else(Problem::not_found)
}

pub(crate) async fn uuid(db: &PgPool, id: EntityId) -> Result<String> {
    let uuid = sqlx::query_scalar!(
        r#"SELECT uuid::text AS "uuid!" FROM entity WHERE id = $1"#,
        id.0
    )
    .fetch_one(db)
    .await?;
    Ok(uuid)
}

/// When each revision was saved.
async fn saved_at(db: &PgPool, revisions: &[i64]) -> Result<HashMap<i64, String>> {
    let rows = sqlx::query!(
        r#"SELECT id, to_char(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS "at!"
        FROM revision WHERE id = ANY($1)"#,
        revisions
    )
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(|row| (row.id, row.at)).collect())
}

pub(crate) struct Details {
    pub uuid: String,
    created_at: String,
}

pub(crate) async fn details(db: &PgPool, ids: &[EntityId]) -> Result<HashMap<EntityId, Details>> {
    let ids: Vec<_> = ids.iter().map(|id| id.0).collect();
    let rows = sqlx::query!(
        r#"SELECT entity.id, uuid::text AS "uuid!",
            to_char(entity.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"')
                AS "created_at!"
        FROM entity WHERE entity.id = ANY($1)"#,
        &ids
    )
    .fetch_all(db)
    .await?;
    let details = rows.into_iter().map(|row| {
        let details = Details {
            uuid: row.uuid,
            created_at: row.created_at,
        };
        (EntityId(row.id), details)
    });
    Ok(details.collect())
}

async fn represent(
    api: &Api,
    content_type: &ContentType,
    mut nodes: Vec<Node>,
) -> Result<Vec<Value>> {
    let mut ids = Vec::new();
    for node in &mut nodes {
        api.content.fit(content_type, &mut node.fields).await?;
        ids.extend(node.id);
        ids.extend(referenced_ids(&node.fields));
    }
    let revisions: Vec<_> = nodes.iter().filter_map(|node| node.revision).collect();
    let saved_at = saved_at(&api.db, &revisions).await?;
    let details = details(&api.db, &ids).await?;
    let media = api.media.by_ids(&ids).await?;

    let data = nodes.iter().filter_map(|node| {
        let about = details.get(&node.id?)?;
        let mut fields = Map::new();
        for field in &content_type.fields {
            let values = node.fields.get(&field.name).into_iter().flatten();
            let mut values: Vec<_> = values
                .filter_map(|value| plain(value, &details, &media))
                .collect();
            let value = if field.multiple {
                Value::Array(values)
            } else if values.is_empty() {
                Value::Null
            } else {
                values.swap_remove(0)
            };
            fields.insert(field.name.clone(), value);
        }
        let is_waiting = node
            .draft
            .as_ref()
            .is_some_and(|draft| node.revision == Some(draft.revision));
        let url = if is_waiting {
            format!("/node/{}/draft", node.id?)
        } else {
            node.url()
        };
        Some(json!({
            "id": about.uuid,
            "type": node.content_type,
            "title": node.title,
            "state": node.state,
            "path": node.alias,
            "url": url,
            "created_at": about.created_at,
            "updated_at": saved_at.get(&node.revision?)?,
            "fields": fields,
        }))
    });
    Ok(data.collect())
}

/// A value as clients see it.
fn plain(
    value: &FieldValue,
    details: &HashMap<EntityId, Details>,
    media: &[Media],
) -> Option<Value> {
    let uuid = |id: &EntityId| Some(&details.get(id)?.uuid);
    Some(match value {
        FieldValue::Text(text) => json!(text),
        FieldValue::Int(number) => json!(number),
        FieldValue::Float(number) => json!(number),
        FieldValue::Bool(yes) => json!(yes),
        FieldValue::Ref(id) => json!(uuid(id)?),
        FieldValue::Date(date) => json!(date),
        FieldValue::DateTime(time) => json!(time),
        FieldValue::Link(link) => json!({ "url": link.url, "title": link.title }),
        FieldValue::Html(html) => json!(html.fill_images(|id| {
            let html = media.iter().find(|item| item.id == id)?.html()?;
            // Clients can send this back to keep the image.
            let image = format!("<img data-media=\"{}\" ", uuid(&id)?);
            Some(html.replacen("<img ", &image, 1))
        })),
    })
}
