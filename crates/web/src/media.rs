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
use rustpal_media::{CREATE_MEDIA, Error as MediaError, Media, MediaFile, PAGE_SIZE, Upload};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{App, Error, Result, node::summary, visitor::Visitor};

pub(crate) const MAX_UPLOAD: usize = 25 * 1024 * 1024;

/// Sends a file to anyone who has the link.
pub(crate) async fn file(State(app): State<App>, Path(name): Path<String>) -> Result<Response> {
    let file = app.media.open(&name).await?;
    let disposition = if file.inline { "inline" } else { "attachment" };
    let headers = [
        (header::CONTENT_TYPE, file.content_type),
        (header::CONTENT_DISPOSITION, disposition),
        // Files never change: a new upload gets a new link.
        (header::CACHE_CONTROL, "public, max-age=31536000, immutable"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
    ];
    let length = [(header::CONTENT_LENGTH, file.contents.meta.size.to_string())];
    Ok((
        headers,
        length,
        Body::from_stream(file.contents.into_stream()),
    )
        .into_response())
}

/// What pages need to show the media.
pub(crate) fn props(media: &Media) -> Value {
    let (alt, width, height) = match &media.file {
        MediaFile::Image { alt, width, height } => (Some(alt), Some(width), Some(height)),
        MediaFile::Document => (None, None, None),
    };
    json!({
        "id": media.id,
        "name": media.name,
        "url": media.url(),
        "thumbnail": media.thumbnail(),
        "srcset": media.srcset(),
        "alt": alt,
        "width": width,
        "height": height,
        "bytes": media.bytes,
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
    match app.media.upload(upload, visitor.account.id()).await {
        Ok(id) => Ok(Json(props(&app.media.get(id).await?)).into_response()),
        Err(MediaError::Entity(EntityError::Invalid(errors))) => Ok(refuse(errors)),
        Err(error) => Err(error.into()),
    }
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
) -> Result<Redirect> {
    let media = app.media.get(EntityId(id)).await?;
    if !media
        .delete_access(&visitor.account, &visitor.permissions)
        .is_allowed()
    {
        return Err(Error::Denied);
    }
    app.media.delete(&media).await?;
    Ok(Redirect::to("/admin/media"))
}
