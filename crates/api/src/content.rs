use std::collections::HashMap;

use axum::{
    Json,
    extract::{Path, Query, State, rejection::QueryRejection},
    http::header,
    response::{IntoResponse, Response},
};
use rustpal_core::{EntityId, FieldValue};
use rustpal_entity::{
    ACCESS_CONTENT, ContentType, LANGCODE, Node, Operation, State as ContentState, referenced_ids,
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
    pub fn limit(&self) -> usize {
        self.limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT) as usize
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
    ContentState::Published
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
    let limit = page.limit();
    let mut ids = sqlx::query_scalar!(
        "SELECT entity.id FROM entity
        JOIN revision_translation ON revision_id = current_revision AND langcode = $1
        WHERE entity_type = 'node' AND bundle = $2 AND state = $3
            AND ($4::bigint IS NULL OR entity.id < $4)
        ORDER BY entity.id DESC LIMIT $5",
        LANGCODE,
        content_type.id,
        filter.state as ContentState,
        page.cursor(),
        limit as i64 + 1
    )
    .fetch_all(&api.db)
    .await?;
    let next_cursor = cut(&mut ids, limit, |id| *id);
    let mut nodes = api.content.load_many(&ids).await?;
    nodes.retain(|node| can_view(&caller, node));
    let data = represent(&api, &content_type, nodes).await?;
    Ok(Json(json!({ "data": data, "next_cursor": next_cursor })))
}

fn can_view(caller: &Caller, node: &Node) -> bool {
    node.access(Operation::View, &caller.account, &caller.permissions)
        .is_allowed()
}

pub(crate) async fn show(
    State(api): State<Api>,
    caller: Caller,
    Path((content_type, id)): Path<(String, String)>,
) -> Result<Response> {
    let node = load(&api, &content_type, &id).await?;
    if !can_view(&caller, &node) {
        return Err(caller.denied());
    }
    let content_type = api.content.content_type(&content_type).await?;
    respond(&api, &content_type, node).await
}

async fn load(api: &Api, content_type: &str, uuid: &str) -> Result<Node> {
    let id = local_id(&api.db, uuid).await?;
    let node = api.content.load(id).await?;
    node.filter(|node| node.content_type == content_type)
        .ok_or_else(Problem::not_found)
}

/// One node, with the version to send back when changing it.
async fn respond(api: &Api, content_type: &ContentType, node: Node) -> Result<Response> {
    let version = format!("\"{}\"", node.revision.unwrap_or_default());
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

pub(crate) struct Details {
    pub uuid: String,
    created_at: String,
    updated_at: String,
}

pub(crate) async fn details(db: &PgPool, ids: &[EntityId]) -> Result<HashMap<EntityId, Details>> {
    let ids: Vec<_> = ids.iter().map(|id| id.0).collect();
    let rows = sqlx::query!(
        r#"SELECT entity.id, uuid::text AS "uuid!",
            to_char(entity.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"')
                AS "created_at!",
            to_char(revision.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"')
                AS "updated_at!"
        FROM entity JOIN revision ON revision.id = current_revision
        WHERE entity.id = ANY($1)"#,
        &ids
    )
    .fetch_all(db)
    .await?;
    let details = rows.into_iter().map(|row| {
        let details = Details {
            uuid: row.uuid,
            created_at: row.created_at,
            updated_at: row.updated_at,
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
        Some(json!({
            "id": about.uuid,
            "type": node.content_type,
            "title": node.title,
            "state": node.state,
            "path": node.alias,
            "url": node.url(),
            "created_at": about.created_at,
            "updated_at": about.updated_at,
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
        FieldValue::Html(html) => json!(html.fill_images(|id| {
            let html = media.iter().find(|item| item.id == id)?.html()?;
            // Clients can send this back to keep the image.
            let image = format!("<img data-media=\"{}\" ", uuid(&id)?);
            Some(html.replacen("<img ", &image, 1))
        })),
    })
}
