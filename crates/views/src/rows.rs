use std::collections::{HashMap, HashSet};

use rustpal_auth::{Account, AccountPermissions};
use rustpal_core::{CacheMetadata, EntityId, FieldValue, is_safe_url};
use rustpal_entity::{ContentType, FieldDefinition, Node, Operation, Term};
use rustpal_media::{ImageStyle, Media, MediaFile, MediaLibrary, Result};
use serde::Serialize;
use time::{OffsetDateTime, format_description::FormatItem, macros::format_description};

use crate::{Column, View, Views};

const DATE_TIME: &[FormatItem<'static>] =
    format_description!("[year]-[month]-[day]T[hour]:[minute]:[second]Z");

/// The style that images in a table are shown in.
const THUMBNAIL: &str = "thumbnail";

/// Who looks at the view. Referenced content is only shown if they may view
/// it.
pub struct Viewer<'a> {
    pub account: &'a Account,
    pub permissions: &'a AccountPermissions,
}

/// What a column shows for one result.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Cell {
    Text {
        text: String,
    },
    /// A page of this site, which the browser can load without a new visit.
    Link {
        text: String,
        url: String,
    },
    /// Anything else with an address: a document, or a web address.
    Url {
        text: String,
        url: String,
    },
    Image {
        src: String,
        alt: String,
    },
    /// A day, as `2026-12-04`.
    Date {
        value: String,
    },
    /// A moment in UTC, as `2026-12-04T10:30:00Z`.
    DateTime {
        value: String,
    },
    /// Several values of one field.
    List {
        cells: Vec<Cell>,
    },
    Empty,
}

/// One result, as the cells of the view's columns.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Row {
    pub node: EntityId,
    pub cells: Vec<Cell>,
    /// The heading it belongs under. Results with the same one next to each
    /// other are in the same group.
    pub group: Option<Cell>,
}

/// The rows of a page of results, and what they were built from.
#[derive(Debug, Default)]
pub struct Table {
    pub rows: Vec<Row>,
    /// Everything the rows depend on, to add to the page's own.
    pub cache: CacheMetadata,
}

/// What a column shows, before it is turned into cells.
enum Piece<'a> {
    Done(Cell),
    Values(&'a FieldDefinition, &'a [FieldValue]),
}

/// Everything that the columns refer to, loaded in one go.
struct Lookup<'a> {
    types: &'a [ContentType],
    /// Content that the viewer may see, by ID.
    nodes: HashMap<i64, Node>,
    terms: HashMap<i64, Term>,
    media: HashMap<i64, Media>,
    style: Option<ImageStyle>,
    /// Unix time of the last change, by node ID.
    updated: HashMap<i64, i64>,
}

impl Views {
    /// Builds the rows that show `nodes` in the view's columns.
    pub async fn rows(
        &self,
        view: &View,
        nodes: &[Node],
        viewer: &Viewer<'_>,
        media: &MediaLibrary,
    ) -> Result<Table> {
        let columns: Vec<&Column> = view
            .display
            .columns()
            .iter()
            .chain(view.group_by.as_ref())
            .collect();
        if columns.is_empty() {
            return Ok(Table::default());
        }
        let types = self.content.types().await?;
        // The columns and their headings come from the content types.
        let mut cache = CacheMetadata::default();
        cache.tags.extend(
            view.content_type
                .iter()
                .map(|id| format!("content_type:{id}")),
        );
        let mut lookup = Lookup {
            types: &types,
            nodes: HashMap::new(),
            terms: HashMap::new(),
            media: HashMap::new(),
            style: None,
            updated: HashMap::new(),
        };

        // Content comes first, because what it refers to has to be loaded too.
        let wanted = wanted_nodes(&columns, nodes, &lookup);
        let wanted: Vec<_> = wanted.into_iter().collect();
        for id in &wanted {
            cache.tags.insert(format!("node:{id}"));
        }
        for node in self.content.load_many(&wanted).await? {
            let access = node.access(Operation::View, viewer.account, viewer.permissions);
            cache = cache.merge(access.cache.clone());
            cache
                .tags
                .insert(format!("content_type:{}", node.content_type));
            if let (true, Some(id)) = (access.is_allowed(), node.id) {
                lookup.nodes.insert(id.0, node);
            }
        }

        let mut terms = HashSet::new();
        let mut files = HashSet::new();
        for node in nodes {
            for column in &columns {
                for piece in pieces(column, node, &lookup) {
                    if let Piece::Values(definition, values) = piece {
                        let ids = values.iter().filter_map(|value| match value {
                            FieldValue::Ref(id) => Some(id.0),
                            _ => None,
                        });
                        match definition.field_type.as_str() {
                            "term" => terms.extend(ids),
                            "media" => files.extend(ids),
                            _ => {}
                        }
                    }
                }
            }
        }
        let terms: Vec<_> = terms.into_iter().collect();
        for term in self.content.terms_by_id(&terms).await? {
            lookup.terms.insert(term.id.0, term);
        }
        let files: Vec<_> = files.into_iter().map(EntityId).collect();
        for file in media.by_ids(&files).await? {
            lookup.media.insert(file.id.0, file);
        }
        lookup.style = media
            .styles()
            .await?
            .into_iter()
            .find(|style| style.id == THUMBNAIL);
        // Also when there is none, because creating it changes the images.
        cache.tags.insert(format!("image_style:{THUMBNAIL}"));
        cache
            .tags
            .extend(terms.iter().map(|id| format!("term:{id}")));
        cache
            .tags
            .extend(files.iter().map(|id| format!("media:{id}")));

        if columns.iter().any(|column| **column == Column::Updated) {
            let ids: Vec<_> = nodes
                .iter()
                .filter_map(|node| node.id.map(|id| id.0))
                .collect();
            let rows = sqlx::query!(
                r#"SELECT entity.id, extract(epoch FROM revision.created_at)::bigint AS "time!"
                FROM entity JOIN revision ON revision.id = current_revision
                WHERE entity.id = ANY($1)"#,
                &ids
            )
            .fetch_all(&self.db)
            .await?;
            lookup.updated = rows.into_iter().map(|row| (row.id, row.time)).collect();
        }

        let rows = nodes
            .iter()
            .filter_map(|node| {
                let id = node.id?;
                let cells = view
                    .display
                    .columns()
                    .iter()
                    .map(|column| cell(column, node, &lookup))
                    .collect();
                let group = view
                    .group_by
                    .as_ref()
                    .map(|column| group_cell(&cell(column, node, &lookup)));
                Some(Row {
                    node: id,
                    cells,
                    group,
                })
            })
            .collect();
        Ok(Table { rows, cache })
    }
}

/// The IDs of the content that the columns show, apart from the results
/// themselves.
fn wanted_nodes(columns: &[&Column], nodes: &[Node], lookup: &Lookup<'_>) -> HashSet<i64> {
    let mut ids = HashSet::new();
    for node in nodes {
        for column in columns {
            let name = match column {
                Column::Referenced { via, .. } => via,
                Column::Field { name } => name,
                _ => continue,
            };
            let is_reference = definition(lookup.types, &node.content_type, name)
                .is_some_and(|definition| definition.field_type == "content");
            if is_reference {
                ids.extend(refs(node.fields.get(name).map_or(&[], Vec::as_slice)));
            }
        }
    }
    ids
}

fn refs(values: &[FieldValue]) -> impl Iterator<Item = i64> {
    values.iter().filter_map(|value| match value {
        FieldValue::Ref(id) => Some(id.0),
        _ => None,
    })
}

fn definition<'a>(
    types: &'a [ContentType],
    content_type: &str,
    name: &str,
) -> Option<&'a FieldDefinition> {
    types
        .iter()
        .find(|kind| kind.id == content_type)?
        .fields
        .iter()
        .find(|field| field.name == name)
}

/// What the column shows for a node.
fn pieces<'a>(column: &Column, node: &'a Node, lookup: &'a Lookup<'a>) -> Vec<Piece<'a>> {
    let done = |cell| vec![Piece::Done(cell)];
    match column {
        Column::Title => done(link(node)),
        Column::Created => done(node.created.map_or(Cell::Empty, moment)),
        Column::Updated => done(
            node.id
                .and_then(|id| lookup.updated.get(&id.0))
                .map_or(Cell::Empty, |time| moment(*time)),
        ),
        Column::Type => done(
            lookup
                .types
                .iter()
                .find(|kind| kind.id == node.content_type)
                .map_or(Cell::Empty, |kind| Cell::Text {
                    text: kind.label.clone(),
                }),
        ),
        Column::Field { name } => own_field(node, name, lookup),
        Column::Referenced { via, field } => {
            let targets = refs(node.fields.get(via).map_or(&[], Vec::as_slice));
            let targets = targets.filter_map(|id| lookup.nodes.get(&id));
            targets
                .flat_map(|target| match field.as_str() {
                    "title" => vec![Piece::Done(link(target))],
                    _ => own_field(target, field, lookup),
                })
                .collect()
        }
    }
}

fn own_field<'a>(node: &'a Node, name: &str, lookup: &'a Lookup<'a>) -> Vec<Piece<'a>> {
    let Some(definition) = definition(lookup.types, &node.content_type, name) else {
        return vec![];
    };
    let values = node.fields.get(name).map_or(&[][..], Vec::as_slice);
    vec![Piece::Values(definition, values)]
}

fn cell(column: &Column, node: &Node, lookup: &Lookup<'_>) -> Cell {
    let cells: Vec<Cell> = pieces(column, node, lookup)
        .into_iter()
        .flat_map(|piece| match piece {
            Piece::Done(cell) => vec![cell],
            Piece::Values(definition, values) => field_cells(definition, values, lookup),
        })
        .filter(|cell| *cell != Cell::Empty)
        .collect();
    match <[Cell; 1]>::try_from(cells) {
        Ok([cell]) => cell,
        Err(cells) if cells.is_empty() => Cell::Empty,
        Err(cells) => Cell::List { cells },
    }
}

fn field_cells(
    definition: &FieldDefinition,
    values: &[FieldValue],
    lookup: &Lookup<'_>,
) -> Vec<Cell> {
    let text = |text: String| Cell::Text { text };
    values
        .iter()
        .map(|value| match (definition.field_type.as_str(), value) {
            ("term", FieldValue::Ref(id)) => lookup
                .terms
                .get(&id.0)
                .map_or(Cell::Empty, |term| text(term.name.clone())),
            ("media", FieldValue::Ref(id)) => lookup
                .media
                .get(&id.0)
                .map_or(Cell::Empty, |file| media_cell(file, lookup.style.as_ref())),
            ("content", FieldValue::Ref(id)) => lookup.nodes.get(&id.0).map_or(Cell::Empty, link),
            // An option that was removed is no longer shown.
            ("list", FieldValue::Text(key)) => definition
                .options
                .iter()
                .find(|option| option.key == *key)
                .map_or(Cell::Empty, |option| text(option.label.clone())),
            (_, FieldValue::Text(value)) => text(value.clone()),
            (_, FieldValue::Html(html)) => text(plain_text(html.as_str())),
            (_, FieldValue::Int(number)) => text(number.to_string()),
            (_, FieldValue::Float(number)) => text(number.to_string()),
            (_, FieldValue::Bool(true)) => text("Yes".into()),
            (_, FieldValue::Bool(false)) => text("No".into()),
            (_, FieldValue::Date(value)) => Cell::Date {
                value: value.clone(),
            },
            (_, FieldValue::DateTime(value)) => Cell::DateTime {
                value: value.clone(),
            },
            (_, FieldValue::Link(link)) => {
                let words = if link.title.trim().is_empty() {
                    link.url.clone()
                } else {
                    link.title.clone()
                };
                // Stored values can predate the check, so it is made again.
                if is_safe_url(&link.url) {
                    Cell::Url {
                        text: words,
                        url: link.url.clone(),
                    }
                } else {
                    text(words)
                }
            }
            (_, FieldValue::Ref(_) | FieldValue::Meta(_)) => Cell::Empty,
        })
        .filter(|cell| *cell != Cell::Empty)
        .collect()
}

fn media_cell(file: &Media, style: Option<&ImageStyle>) -> Cell {
    match &file.file {
        MediaFile::Image { alt, .. } => {
            let src = style
                .and_then(|style| file.style_url(style))
                .or_else(|| file.thumbnail());
            match src {
                Some(src) => Cell::Image {
                    src,
                    alt: alt.clone(),
                },
                None => Cell::Empty,
            }
        }
        MediaFile::Document => Cell::Url {
            text: file.name.clone(),
            url: file.url(),
        },
    }
}

fn link(node: &Node) -> Cell {
    Cell::Link {
        text: node.title.clone(),
        url: node.url(),
    }
}

fn moment(unix: i64) -> Cell {
    let value = OffsetDateTime::from_unix_timestamp(unix)
        .ok()
        .and_then(|time| time.format(DATE_TIME).ok());
    value.map_or(Cell::Empty, |value| Cell::DateTime { value })
}

/// The heading for a value, shown like the cells are. Moments are grouped by
/// their day in UTC.
fn group_cell(cell: &Cell) -> Cell {
    match cell {
        Cell::Link { text, .. } | Cell::Url { text, .. } => Cell::Text { text: text.clone() },
        Cell::Image { alt, .. } => Cell::Text { text: alt.clone() },
        Cell::DateTime { value } => Cell::Date {
            value: value.chars().take(10).collect(),
        },
        Cell::List { cells } => {
            let parts: Vec<_> = cells.iter().map(group_text).collect();
            Cell::Text {
                text: parts.join(", "),
            }
        }
        other => other.clone(),
    }
}

fn group_text(cell: &Cell) -> String {
    match group_cell(cell) {
        Cell::Text { text } => text,
        Cell::Date { value } => value,
        _ => String::new(),
    }
}

/// Formatted text without its tags, for a cell that only shows text.
fn plain_text(html: &str) -> String {
    let mut text = String::new();
    let mut in_tag = false;
    for c in html.chars() {
        match c {
            '<' => {
                in_tag = true;
                text.push(' ');
            }
            '>' if in_tag => in_tag = false,
            _ if !in_tag => text.push(c),
            _ => {}
        }
    }
    let text = text
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&");
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}
