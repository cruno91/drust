//! `fields` and `include`: what a client asks to get in one request.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use rustpal_core::EntityId;
use rustpal_entity::{ContentType, Node, Term};
use rustpal_media::Media;
use serde_json::{Map, Value, json};

use crate::{
    Api,
    caller::Caller,
    content::{details, represent_any, viewable},
    library,
    problem::{Problem, Result},
};

/// How many levels of references `include` follows.
pub(crate) const MAX_DEPTH: usize = 2;
/// How many items one response includes. Further references stay as IDs.
pub(crate) const MAX_INCLUDED: usize = 50;
/// How many references one response looks at, sent or not. References that
/// the caller may not see use up part of it.
const MAX_LOOKED_AT: usize = 4 * MAX_INCLUDED;

/// What an item has besides its fields.
const OWN: [&str; 6] = ["title", "state", "path", "created_at", "updated_at", "meta"];
/// Always sent, so that a client can tell what an item is and where it is.
const ALWAYS: [&str; 3] = ["id", "type", "url"];

/// What a client asked to be sent.
#[derive(Debug, Default, Clone)]
pub(crate) struct Options {
    /// `None` sends everything.
    pub fields: Option<BTreeSet<String>>,
    /// Each path is the names of reference fields, from the listed content.
    pub include: Vec<Vec<String>>,
}

fn value<'a>(pairs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    pairs
        .iter()
        .rev()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}

impl Options {
    pub fn parse(pairs: &[(String, String)], types: &[ContentType]) -> Result<Self> {
        let mut options = Self::default();
        if let Some(text) = value(pairs, "fields") {
            let mut known: BTreeSet<&str> = OWN.into_iter().collect();
            known.extend(
                types
                    .iter()
                    .flat_map(|kind| &kind.fields)
                    .map(|f| f.name.as_str()),
            );
            let mut chosen = BTreeSet::new();
            for name in text
                .split(',')
                .map(str::trim)
                .filter(|name| !name.is_empty())
            {
                if !known.contains(name) && !ALWAYS.contains(&name) {
                    let detail = format!("`{name}` is not a field of any content type.");
                    return Err(Problem::parameter("fields", detail));
                }
                chosen.insert(name.to_owned());
            }
            options.fields = Some(chosen);
        }
        if let Some(text) = value(pairs, "include") {
            let references: BTreeSet<&str> = types
                .iter()
                .flat_map(|kind| &kind.fields)
                .filter(|field| matches!(field.field_type.as_str(), "term" | "media" | "content"))
                .map(|field| field.name.as_str())
                .collect();
            for path in text
                .split(',')
                .map(str::trim)
                .filter(|path| !path.is_empty())
            {
                let path: Vec<String> = path.split('.').map(str::to_owned).collect();
                if path.len() > MAX_DEPTH {
                    let detail = format!("It can follow at most {MAX_DEPTH} levels.");
                    return Err(Problem::parameter("include", detail));
                }
                if let Some(name) = path.iter().find(|name| !references.contains(name.as_str())) {
                    let detail = format!("`{name}` is not a field that refers to other things.");
                    return Err(Problem::parameter("include", detail));
                }
                if !options.include.contains(&path) {
                    options.include.push(path);
                }
            }
        }
        Ok(options)
    }

    /// Leaves out what was not asked for.
    pub fn trim(&self, item: &mut Value) {
        let (Some(chosen), Some(item)) = (&self.fields, item.as_object_mut()) else {
            return;
        };
        item.retain(|name, _| {
            ALWAYS.contains(&name.as_str()) || name == "fields" || chosen.contains(name)
        });
        if let Some(Value::Object(fields)) = item.get_mut("fields") {
            fields.retain(|name, _| chosen.contains(name));
        }
    }
}

enum Loaded {
    Node(Node),
    Term(Term),
    Media(Media),
}

/// The things that the content refers to, as far as the caller may see them,
/// each once. They come in the order that they were found.
///
/// One check decides what the caller sees, for lists and for these: whatever
/// the caller cannot see is left out, so that it stays a bare ID in the
/// content and nothing about it is revealed.
pub(crate) async fn included(
    api: &Api,
    caller: &Caller,
    roots: &[Node],
    options: &Options,
) -> Result<Vec<Value>> {
    if options.include.is_empty() {
        return Ok(vec![]);
    }
    let nodes: HashMap<EntityId, &Node> = roots
        .iter()
        .filter_map(|node| Some((node.id?, node)))
        .collect();
    let mut loaded: HashMap<EntityId, Loaded> = HashMap::new();
    let mut tried: HashSet<EntityId> = nodes.keys().copied().collect();
    let mut order: Vec<EntityId> = vec![];
    let mut looked_at = 0;
    // The nodes found at each path, from which the next level continues.
    let mut level: BTreeMap<Vec<String>, Vec<EntityId>> =
        BTreeMap::from([(vec![], nodes.keys().copied().collect())]);

    for depth in 0..MAX_DEPTH {
        let mut next: BTreeMap<Vec<String>, Vec<EntityId>> = BTreeMap::new();
        for path in options.include.iter().filter(|path| path.len() > depth) {
            let Some(parents) = level.get(&path[..depth]) else {
                continue;
            };
            let mut ids = vec![];
            for parent in parents {
                let from_roots = nodes.get(parent).copied();
                let from_loaded = match loaded.get(parent) {
                    Some(Loaded::Node(node)) => Some(node),
                    _ => None,
                };
                if let Some(node) = from_roots.or(from_loaded) {
                    ids.extend(references(node, &path[depth]));
                }
            }
            // What was found for another path already is in `loaded`.
            for id in &ids {
                if loaded.contains_key(id) && !order.contains(id) && order.len() < MAX_INCLUDED {
                    order.push(*id);
                }
            }
            // The rest is loaded in batches that are no bigger than the room
            // that is left, so that a node with thousands of references does
            // not load them all, and nothing is loaded once the cap is reached.
            let mut waiting: Vec<EntityId> = vec![];
            for id in &ids {
                if !tried.contains(id) && !waiting.contains(id) {
                    waiting.push(*id);
                }
            }
            let mut waiting = waiting.into_iter();
            while order.len() < MAX_INCLUDED && looked_at < MAX_LOOKED_AT {
                let room = (MAX_INCLUDED - order.len()).min(MAX_LOOKED_AT - looked_at);
                let batch: Vec<EntityId> = waiting.by_ref().take(room).collect();
                if batch.is_empty() {
                    break;
                }
                looked_at += batch.len();
                tried.extend(batch.iter().copied());
                load(api, caller, &batch, &mut loaded).await?;
                for id in batch {
                    if loaded.contains_key(&id) && order.len() < MAX_INCLUDED {
                        order.push(id);
                    }
                }
            }
            // Only what is sent is followed further.
            let found_nodes: Vec<EntityId> = ids
                .iter()
                .filter(|id| order.contains(id) && matches!(loaded.get(*id), Some(Loaded::Node(_))))
                .copied()
                .collect();
            next.entry(path[..=depth].to_vec())
                .or_default()
                .extend(found_nodes);
        }
        level.extend(next);
    }
    present(api, &order, loaded, options).await
}

/// The IDs that a field of the node refers to.
fn references(node: &Node, field: &str) -> Vec<EntityId> {
    node.fields
        .get(field)
        .into_iter()
        .flatten()
        .filter_map(|value| match value {
            rustpal_core::FieldValue::Ref(id) => Some(*id),
            _ => None,
        })
        .collect()
}

/// Loads what the caller may see, of the IDs.
async fn load(
    api: &Api,
    caller: &Caller,
    ids: &[EntityId],
    loaded: &mut HashMap<EntityId, Loaded>,
) -> Result<()> {
    if ids.is_empty() {
        return Ok(());
    }
    let raw: Vec<i64> = ids.iter().map(|id| id.0).collect();
    let kinds = sqlx::query!(
        "SELECT id, entity_type FROM entity WHERE id = ANY($1)",
        &raw
    )
    .fetch_all(&api.db)
    .await?;
    let of = |kind: &str| -> Vec<i64> {
        kinds
            .iter()
            .filter(|row| row.entity_type == kind)
            .map(|row| row.id)
            .collect()
    };
    let nodes = api.content.load_many(&of("node")).await?;
    for node in viewable(api, caller, nodes).await? {
        if let Some(id) = node.id {
            loaded.insert(id, Loaded::Node(node));
        }
    }
    for term in api.content.terms_by_id(&of("term")).await? {
        loaded.insert(term.id, Loaded::Term(term));
    }
    let media: Vec<_> = of("media").into_iter().map(EntityId).collect();
    for item in api.media.by_ids(&media).await? {
        loaded.insert(item.id, Loaded::Media(item));
    }
    Ok(())
}

async fn present(
    api: &Api,
    order: &[EntityId],
    mut loaded: HashMap<EntityId, Loaded>,
    options: &Options,
) -> Result<Vec<Value>> {
    let ids: Vec<_> = order.to_vec();
    let details = details(&api.db, &ids).await?;
    let styles = api.media.styles().await?;
    let mut nodes = vec![];
    for id in order {
        if let Some(Loaded::Node(node)) = loaded.get(id) {
            nodes.push(node.clone());
        }
    }
    let mut shown: HashMap<EntityId, Value> =
        represent_any(api, nodes).await?.into_iter().collect();
    let mut out = vec![];
    for id in order {
        let Some(about) = details.get(id) else {
            continue;
        };
        let item = match loaded.remove(id) {
            Some(Loaded::Node(_)) => shown.remove(id).map(|mut item| {
                options.trim(&mut item);
                with_kind(item, "content")
            }),
            Some(Loaded::Term(term)) => Some(with_kind(
                json!({ "id": about.uuid, "name": term.name, "url": term.url() }),
                "term",
            )),
            Some(Loaded::Media(media)) => Some(with_kind(
                library::represent(&media, about, &styles),
                "media",
            )),
            None => None,
        };
        out.extend(item);
    }
    Ok(out)
}

fn with_kind(mut item: Value, kind: &str) -> Value {
    if let Some(map) = item.as_object_mut() {
        let mut ordered = Map::new();
        // Media already has a `kind` of its own.
        ordered.insert("entity".into(), json!(kind));
        ordered.append(map);
        *map = ordered;
    }
    item
}
