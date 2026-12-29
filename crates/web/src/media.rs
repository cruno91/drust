use std::collections::BTreeMap;

use axum::{
    Extension, Json,
    body::Body,
    extract::{Multipart, Path, Query, State, multipart::MultipartError},
    http::{StatusCode, header},
    response::{IntoResponse, Redirect, Response},
};
use rustpal_core::EntityId;
use rustpal_entity::{Error as EntityError, Operation};
use rustpal_media::{
    ADMINISTER_IMAGE_STYLES, CREATE_MEDIA, Error as MediaError, ImageStyle, Media, MediaFile,
    OpenFile, PAGE_SIZE, Upload,
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{App, Error, Result, node::summary, visitor::Visitor};

pub(crate) const MAX_UPLOAD: usize = 25 * 1024 * 1024;

/// Sends a file to anyone who has the link.
pub(crate) async fn file(State(app): State<App>, Path(name): Path<String>) -> Result<Response> {
    Ok(send(app.media.open(&name).await?))
}

fn send(file: OpenFile) -> Response {
    let disposition = if file.inline { "inline" } else { "attachment" };
    let headers = [
        (header::CONTENT_TYPE, file.content_type),
        (header::CONTENT_DISPOSITION, disposition),
        // Files never change: a new upload gets a new link.
        (header::CACHE_CONTROL, "public, max-age=31536000, immutable"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
    ];
    let length = [(header::CONTENT_LENGTH, file.contents.meta.size.to_string())];
    (
        headers,
        length,
        Body::from_stream(file.contents.into_stream()),
    )
        .into_response()
}

/// Sends an image in a style, making it first if nobody has asked for it yet.
pub(crate) async fn styled_file(
    State(app): State<App>,
    Path((style, name)): Path<(String, String)>,
) -> Result<Response> {
    let file = app.media.open_styled(&style, &name).await?;
    Ok(send(file))
}

/// The focal point is stored as `f32`, which would show as 0.8999999761581421
/// when it is 0.9.
fn rounded(coordinate: f32) -> f64 {
    (f64::from(coordinate) * 10_000.0).round() / 10_000.0
}

/// What pages need to show the media.
pub(crate) fn props(media: &Media) -> Value {
    props_in(media, None)
}

/// What pages need to show the media, in the style if there is one.
pub(crate) fn props_in(media: &Media, style: Option<&ImageStyle>) -> Value {
    let (alt, width, height) = match &media.file {
        MediaFile::Image { alt, width, height } => (Some(alt), Some(width), Some(height)),
        MediaFile::Document => (None, None, None),
    };
    let styled = style.and_then(|style| Some((media.style_url(style)?, media.style_size(style)?)));
    let (url, srcset, width, height) = match styled {
        Some((url, (width, height))) => (url, String::new(), Some(width), Some(height)),
        None => (media.url(), media.srcset(), width.copied(), height.copied()),
    };
    json!({
        "id": media.id,
        "name": media.name,
        "url": url,
        "thumbnail": media.thumbnail(),
        "srcset": srcset,
        "alt": alt,
        "width": width,
        "height": height,
        "bytes": media.bytes,
        "focalPoint": [rounded(media.focal_point.0), rounded(media.focal_point.1)],
    })
}

fn require_library(visitor: &Visitor) -> Result<()> {
    if rustpal_media::can_browse(&visitor.permissions) {
        Ok(())
    } else {
        Err(Error::Denied)
    }
}

pub(crate) async fn library(Extension(visitor): Extension<Visitor>) -> Result<Response> {
    require_library(&visitor)?;
    Ok(visitor.page("AdminMedia", json!({})))
}

#[derive(Deserialize)]
pub(crate) struct Search {
    #[serde(default)]
    text: String,
    #[serde(default)]
    images: bool,
    #[serde(default)]
    page: u32,
}

/// Results for the file browser.
pub(crate) async fn items(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Query(search): Query<Search>,
) -> Result<Response> {
    require_library(&visitor)?;
    let found = app
        .media
        .search(&search.text, search.images, search.page)
        .await?;
    let body = json!({
        "items": found.iter().map(props).collect::<Vec<_>>(),
        "hasMore": i64::try_from(found.len()).is_ok_and(|found| found == PAGE_SIZE),
        "canUpload": visitor.permissions.has(&CREATE_MEDIA),
    });
    Ok(Json(body).into_response())
}

async fn read_upload(mut form: Multipart) -> Result<Upload, MultipartError> {
    let mut upload = Upload::default();
    while let Some(field) = form.next_field().await? {
        match field.name() {
            Some("file") => {
                upload.file_name = field.file_name().unwrap_or_default().to_owned();
                upload.bytes = field.bytes().await?.into();
            }
            Some("alt") => upload.alt = field.text().await?,
            _ => {}
        }
    }
    Ok(upload)
}

pub(crate) async fn upload(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    form: Multipart,
) -> Result<Response> {
    visitor.require(&CREATE_MEDIA)?;
    let refuse = |errors: BTreeMap<String, String>| {
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({ "errors": errors })),
        )
            .into_response()
    };
    let upload = match read_upload(form).await {
        Ok(upload) => upload,
        Err(error) => {
            let message = if error.status() == StatusCode::PAYLOAD_TOO_LARGE {
                "This file is too large. The limit is 25 MB."
            } else {
                "The upload was interrupted. Try again."
            };
            return Ok(refuse(BTreeMap::from([(
                "file".to_owned(),
                message.to_owned(),
            )])));
        }
    };
    // The database cannot store the NUL character in text.
    let nul = Error::NulCharacter.to_string();
    for (field, text) in [("alt", &upload.alt), ("file", &upload.file_name)] {
        if text.contains('\0') {
            return Ok(refuse(BTreeMap::from([(field.to_owned(), nul)])));
        }
    }
    match app.media.upload(upload, visitor.account.id()).await {
        Ok(id) => Ok(Json(props(&app.media.get(id).await?)).into_response()),
        Err(MediaError::Entity(EntityError::Invalid(errors))) => Ok(refuse(errors)),
        Err(error) => Err(error.into()),
    }
}

/// The image in the thumbnail style, to show where crops will fall.
async fn preview(app: &App, media: &Media) -> Result<Option<String>> {
    let style = app.media.style("thumbnail").await?;
    Ok(style.and_then(|style| media.style_url(&style)))
}

async fn item_props(app: &App, visitor: &Visitor, media: &Media) -> Result<Value> {
    let used_by = app.media.used_by(media).await?;
    let in_blocks = app.layout.uses_image(media.id).await?;
    let mut nodes = app.content.load_many(&used_by).await?;
    nodes.retain(|node| {
        node.access(Operation::View, &visitor.account, &visitor.permissions)
            .is_allowed()
    });
    let can_edit = media
        .edit_access(&visitor.account, &visitor.permissions)
        .is_allowed();
    let can_delete = media
        .delete_access(&visitor.account, &visitor.permissions)
        .is_allowed();
    Ok(json!({
        "item": props(media),
        "preview": preview(app, media).await?,
        "usedBy": nodes.iter().map(summary).collect::<Vec<_>>(),
        "uses": used_by.len() + usize::from(in_blocks),
        "inBlocks": in_blocks,
        "canEdit": can_edit,
        "canDelete": can_delete,
    }))
}

pub(crate) async fn show(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path(id): Path<i64>,
) -> Result<Response> {
    require_library(&visitor)?;
    let media = app.media.get(EntityId(id)).await?;
    Ok(visitor.page("AdminMediaItem", item_props(&app, &visitor, &media).await?))
}

#[derive(Deserialize)]
pub(crate) struct Details {
    name: String,
    #[serde(default)]
    alt: String,
}

pub(crate) async fn update(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path(id): Path<i64>,
    Json(details): Json<Details>,
) -> Result<Response> {
    let media = app.media.get(EntityId(id)).await?;
    if !media
        .edit_access(&visitor.account, &visitor.permissions)
        .is_allowed()
    {
        return Err(Error::Denied);
    }
    match app.media.update(&media, &details.name, &details.alt).await {
        Ok(()) => Ok(Redirect::to("/admin/media").into_response()),
        Err(MediaError::Entity(EntityError::Invalid(errors))) => {
            let props = item_props(&app, &visitor, &media).await?;
            Ok(visitor.invalid("AdminMediaItem", props, &errors))
        }
        Err(error) => Err(error.into()),
    }
}

pub(crate) async fn delete(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path(id): Path<i64>,
) -> Result<Response> {
    let media = app.media.get(EntityId(id)).await?;
    if !media
        .delete_access(&visitor.account, &visitor.permissions)
        .is_allowed()
    {
        return Err(Error::Denied);
    }
    // Deleting a file that pages show would take it out of them without anyone
    // noticing, so it is refused until it is not used.
    let refuse = async |message: String| -> Result<Response> {
        let props = item_props(&app, &visitor, &media).await?;
        let errors = BTreeMap::from([("form".to_owned(), message)]);
        Ok(visitor.invalid("AdminMediaItem", props, &errors))
    };
    if let Some(message) = in_use(&app, &visitor, &media).await? {
        return refuse(message).await;
    }
    // Checked again where nobody can start using the file in the meantime.
    if !app.media.delete(&media).await? {
        let message = "This file is used by content. Remove it from there first.";
        return refuse(message.to_owned()).await;
    }
    Ok(Redirect::to("/admin/media").into_response())
}

/// Says what uses the file, if anything does.
async fn in_use(app: &App, visitor: &Visitor, media: &Media) -> Result<Option<String>> {
    let used_by = app.media.used_by(media).await?;
    let in_blocks = app.layout.uses_image(media.id).await?;
    let mut nodes = app.content.load_many(&used_by).await?;
    nodes.retain(|node| {
        node.access(Operation::View, &visitor.account, &visitor.permissions)
            .is_allowed()
    });
    let mut names: Vec<String> = nodes
        .iter()
        .take(3)
        .map(|node| format!("\u{201c}{}\u{201d}", node.title))
        .collect();
    if in_blocks {
        names.push("a block".to_owned());
    }
    let others = (used_by.len() + usize::from(in_blocks)).saturating_sub(names.len());
    if others > 0 && names.is_empty() {
        // Only content that the visitor cannot see uses the file.
        let message = if others == 1 {
            "This file is used by content that you cannot see. Ask someone who can to remove it from there first."
        } else {
            "This file is used by several pieces of content that you cannot see. Ask someone who can to remove it from there first."
        };
        return Ok(Some(message.to_owned()));
    }
    if others > 0 {
        names.push(format!("{others} more"));
    }
    Ok(match names.as_slice() {
        [] => None,
        [only] => Some(format!(
            "This file is used by {only}. Remove it from there first."
        )),
        [first @ .., last] => Some(format!(
            "This file is used by {} and {last}. Remove it from there first.",
            first.join(", ")
        )),
    })
}

#[derive(Deserialize)]
pub(crate) struct FocalPoint {
    x: f32,
    y: f32,
}

pub(crate) async fn set_focal_point(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path(id): Path<i64>,
    Json(point): Json<FocalPoint>,
) -> Result<Response> {
    let media = app.media.get(EntityId(id)).await?;
    if !media
        .edit_access(&visitor.account, &visitor.permissions)
        .is_allowed()
    {
        return Err(Error::Denied);
    }
    match app.media.set_focal_point(&media, point.x, point.y).await {
        Ok(()) => Ok(Redirect::to(&format!("/admin/media/{id}")).into_response()),
        Err(MediaError::Entity(EntityError::Invalid(errors))) => {
            let props = item_props(&app, &visitor, &media).await?;
            Ok(visitor.invalid("AdminMediaItem", props, &errors))
        }
        Err(error) => Err(error.into()),
    }
}

async fn styles_props(app: &App) -> Result<Value> {
    let styles = app.media.styles().await?;
    let types = app.content.types().await?;
    let styles: Vec<_> = styles
        .iter()
        .map(|style| {
            let users: Vec<_> = types
                .iter()
                .filter(|content_type| uses_style(content_type, &style.id))
                .map(|content_type| &content_type.label)
                .collect();
            json!({ "style": style, "usedBy": users })
        })
        .collect();
    Ok(json!({ "styles": styles }))
}

fn uses_style(content_type: &rustpal_entity::ContentType, id: &str) -> bool {
    content_type
        .fields
        .iter()
        .any(|field| field.image_style.as_deref() == Some(id))
}

pub(crate) async fn styles(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
) -> Result<Response> {
    visitor.require(&ADMINISTER_IMAGE_STYLES)?;
    Ok(visitor.page("AdminImageStyles", styles_props(&app).await?))
}

/// Shows the styles again with what went wrong. The keys of errors for an
/// existing style start with its ID.
async fn refuse_style(
    app: &App,
    visitor: &Visitor,
    errors: &BTreeMap<String, String>,
) -> Result<Response> {
    let visitor = Visitor {
        url: "/admin/media/styles".to_owned(),
        ..visitor.clone()
    };
    Ok(visitor.invalid("AdminImageStyles", styles_props(app).await?, errors))
}

pub(crate) async fn create_style(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Json(style): Json<ImageStyle>,
) -> Result<Response> {
    visitor.require(&ADMINISTER_IMAGE_STYLES)?;
    match app.media.create_style(&style).await {
        Ok(()) => Ok(Redirect::to("/admin/media/styles").into_response()),
        Err(MediaError::Entity(EntityError::Invalid(errors))) => {
            refuse_style(&app, &visitor, &errors).await
        }
        Err(error) => Err(error.into()),
    }
}

#[derive(Deserialize)]
pub(crate) struct StyleChange {
    original: ImageStyle,
    changed: ImageStyle,
}

pub(crate) async fn update_style(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path(id): Path<String>,
    Json(form): Json<StyleChange>,
) -> Result<Response> {
    visitor.require(&ADMINISTER_IMAGE_STYLES)?;
    if form.original.id != id {
        return Err(Error::NotFound);
    }
    let errors = match app.media.update_style(&form.original, &form.changed).await {
        Ok(()) => return Ok(Redirect::to("/admin/media/styles").into_response()),
        Err(MediaError::Entity(EntityError::Invalid(errors))) => errors
            .into_iter()
            .map(|(field, message)| (format!("{id}.{field}"), message))
            .collect(),
        Err(MediaError::Entity(EntityError::Conflict)) => {
            let message = "Someone else has changed this style since you opened it.";
            BTreeMap::from([(format!("{id}.form"), message.to_owned())])
        }
        Err(error) => return Err(error.into()),
    };
    refuse_style(&app, &visitor, &errors).await
}

pub(crate) async fn delete_style(
    State(app): State<App>,
    Extension(visitor): Extension<Visitor>,
    Path(id): Path<String>,
) -> Result<Response> {
    visitor.require(&ADMINISTER_IMAGE_STYLES)?;
    let style = app.media.style(&id).await?.ok_or(Error::NotFound)?;
    // The library refuses if a media field uses the style.
    match app.media.delete_style(&style).await {
        Ok(()) => {}
        Err(MediaError::Entity(EntityError::Invalid(errors))) => {
            let errors = errors
                .into_iter()
                .map(|(field, message)| (format!("{id}.{field}"), message))
                .collect();
            return refuse_style(&app, &visitor, &errors).await;
        }
        Err(error) => return Err(error.into()),
    }
    Ok(Redirect::to("/admin/media/styles").into_response())
}
