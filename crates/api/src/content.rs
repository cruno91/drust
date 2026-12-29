use std::collections::HashMap;

use axum::{
    Json,
    extract::{Path, Query, RawQuery, State, rejection::QueryRejection},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use rustpal_core::{EntityId, FieldValue};
use rustpal_entity::{
    ACCESS_CONTENT, ContentType, Head, LANGCODE, Node, Operation, State as ContentState, Workflow,
    image_of, referenced_ids,
};
use rustpal_media::Media;
use rustpal_views::Selection;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use sqlx::PgPool;

use crate::{
    Api,
    cache::Tags,
    caller::Caller,
    include::{self, Options},
    problem::{Problem, Result},
    query::ListQuery,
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

/// The parts of the query string, decoded.
pub(crate) fn pairs(raw: Option<String>) -> Vec<(String, String)> {
    let raw = raw.unwrap_or_default();
    url::form_urlencoded::parse(raw.as_bytes())
        .into_owned()
        .collect()
}

pub(crate) async fn list(
    State(api): State<Api>,
    caller: Caller,
    Path(content_type): Path<String>,
    RawQuery(raw): RawQuery,
    page: Result<Query<Page>, QueryRejection>,
    filter: Result<Query<Filter>, QueryRejection>,
) -> Result<Response> {
    caller.require(&ACCESS_CONTENT)?;
    let content_type = api.content.content_type(&content_type).await?;
    let (Query(page), Query(filter)) = (page?, filter?);
    let pairs = pairs(raw);
    let options = Options::parse(&pairs, &api.content.types().await?)?;
    let limit = page.limit()?;
    let query = ListQuery::parse(&api, &content_type, &pairs).await?;
    let mut next_offset = None;
    let (ids, next_cursor) = if query.is_plain() || filter.state != ContentState::published() {
        if let Some(name) = &query.first {
            return Err(Problem::parameter(
                name,
                "It only works for published content.",
            ));
        }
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
        (ids, next_cursor)
    } else {
        if page.cursor().is_some() && !query.uses_cursor() {
            let detail =
                "A cursor only works in the order of the IDs, newest first. Use page[offset].";
            return Err(Problem::parameter("cursor", detail));
        }
        let selection = Selection {
            content_type: Some(&content_type.id),
            filters: &query.filters,
            sort: &query.sort,
            before: page.cursor().filter(|_| query.uses_cursor()),
        };
        let offset = query.offset.unwrap_or(0);
        let mut ids = api.views.ids(&selection, limit as i64 + 1, offset).await?;
        if query.uses_cursor() {
            let next_cursor = cut(&mut ids, limit, |id| *id);
            (ids, next_cursor)
        } else {
            let more = ids.len() > limit;
            ids.truncate(limit);
            next_offset = more.then_some(offset + limit as i64);
            (ids, None)
        }
    };
    let nodes = api.content.load_many(&ids).await?;
    let nodes = viewable(&api, &caller, nodes).await?;
    let included = include::included(&api, &caller, &nodes, &options).await?;
    let tags = Tags::of_nodes(&nodes).list();
    let mut data = represent(&api, &content_type, nodes).await?;
    data.iter_mut().for_each(|item| options.trim(item));
    let mut body = json!({ "data": data, "next_cursor": next_cursor });
    if query.offset.is_some() || !query.sort.is_empty() {
        body["next_offset"] = json!(next_offset);
    }
    if !options.include.is_empty() {
        body["included"] = json!(included);
    }
    Ok((tags, Json(body)).into_response())
}

/// The nodes that the caller may view. Whoever holds a transition out of the
/// state of a node may view it, so the workflow of each type is read, once.
pub(crate) async fn viewable(api: &Api, caller: &Caller, nodes: Vec<Node>) -> Result<Vec<Node>> {
    let mut workflows: HashMap<String, Option<Workflow>> = HashMap::new();
    let mut kept = Vec::with_capacity(nodes.len());
    for node in nodes {
        if !workflows.contains_key(&node.content_type) {
            let content_type = api.content.content_type(&node.content_type).await?;
            let workflow = api.content.workflow_of(&content_type).await?;
            workflows.insert(node.content_type.clone(), workflow);
        }
        let workflow = workflows.get(&node.content_type).and_then(Option::as_ref);
        let allowed = node
            .access_in(
                Operation::View,
                &caller.account,
                &caller.permissions,
                workflow,
            )
            .is_allowed();
        if allowed {
            kept.push(node);
        }
    }
    Ok(kept)
}

pub(crate) async fn can_view(api: &Api, caller: &Caller, node: &Node) -> Result<bool> {
    Ok(!viewable(api, caller, vec![node.clone()]).await?.is_empty())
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
    RawQuery(raw): RawQuery,
    version: Result<Query<Version>, QueryRejection>,
) -> Result<Response> {
    let mut node = load(&api, &content_type, &id).await?;
    if version?.version == WhichVersion::Latest {
        node = api.content.latest(node).await?;
    }
    let content_type = api.content.content_type(&content_type).await?;
    if !can_view(&api, &caller, &node).await? {
        return Err(caller.denied());
    }
    let options = Options::parse(&pairs(raw), &api.content.types().await?)?;
    let included = include::included(&api, &caller, std::slice::from_ref(&node), &options).await?;
    let tags = Tags::of_nodes(std::slice::from_ref(&node));
    // Plans for the content are for those who may change it.
    let schedules = crate::editorial::schedules_for(&api, &caller, &node).await?;
    let response = respond_with(&api, &content_type, node, &options, included, schedules).await?;
    Ok((tags, response).into_response())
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
pub(crate) async fn respond(
    api: &Api,
    content_type: &ContentType,
    node: Node,
    options: &Options,
    included: Vec<Value>,
) -> Result<Response> {
    respond_with(api, content_type, node, options, included, None).await
}

/// Like `respond`, with the planned changes of the node when there are some
/// to show.
pub(crate) async fn respond_with(
    api: &Api,
    content_type: &ContentType,
    node: Node,
    options: &Options,
    included: Vec<Value>,
    schedules: Option<Vec<Value>>,
) -> Result<Response> {
    let version = etag(&node);
    let mut data = represent(api, content_type, vec![node]).await?;
    let mut item = data.pop().unwrap_or(Value::Null);
    options.trim(&mut item);
    if !options.include.is_empty() {
        item["included"] = json!(included);
    }
    if let Some(schedules) = schedules {
        item["schedules"] = json!(schedules);
    }
    let headers = [
        (header::ETAG, version),
        (header::CACHE_CONTROL, "no-cache".to_owned()),
    ];
    Ok((headers, Json(item)).into_response())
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

/// Like `represent`, for nodes of any type, with the ID of each. Nodes that
/// cannot be shown are left out.
pub(crate) async fn represent_any(api: &Api, nodes: Vec<Node>) -> Result<Vec<(EntityId, Value)>> {
    let mut types: Vec<String> = vec![];
    for node in &nodes {
        if !types.contains(&node.content_type) {
            types.push(node.content_type.clone());
        }
    }
    let ids: Vec<_> = nodes.iter().filter_map(|node| node.id).collect();
    let about = details(&api.db, &ids).await?;
    let mut shown = HashMap::new();
    for id in types {
        let content_type = api.content.content_type(&id).await?;
        let group: Vec<_> = nodes
            .iter()
            .filter(|node| node.content_type == id)
            .cloned()
            .collect();
        for item in represent(api, &content_type, group).await? {
            let node = about
                .iter()
                .find(|(_, details)| item["id"] == details.uuid.as_str())
                .map(|(node, _)| *node);
            if let Some(node) = node {
                shown.insert(node, item);
            }
        }
    }
    Ok(ids
        .into_iter()
        .filter_map(|id| Some((id, shown.remove(&id)?)))
        .collect())
}

pub(crate) async fn represent(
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
    let site_name = api.layout.site().await?.name;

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
        let image = image_of(node, content_type).and_then(|id| {
            media
                .iter()
                .find(|item| item.id == id)
                .filter(|item| item.html().is_some())
                .map(Media::url)
        });
        let head = Head::for_node(node, content_type, &site_name, &api.site_url, image);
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
            "meta": {
                "title": head.share_title,
                "description": head.description,
                "canonical": head.canonical,
                "image": head.image,
                "noindex": head.noindex,
            },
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
        FieldValue::Meta(meta) => json!({
            "title": meta.title,
            "description": meta.description,
            "noindex": meta.noindex,
        }),
        FieldValue::Html(html) => json!(html.fill_images(|id| {
            let html = media.iter().find(|item| item.id == id)?.html()?;
            // Clients can send this back to keep the image.
            let image = format!("<img data-media=\"{}\" ", uuid(&id)?);
            Some(html.replacen("<img ", &image, 1))
        })),
    })
}
