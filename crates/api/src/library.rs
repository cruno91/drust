use axum::{
    Json,
    extract::{Path, Query, State, rejection::QueryRejection},
};
use rustpal_core::EntityId;
use rustpal_entity::ACCESS_CONTENT;
use rustpal_media::{ImageStyle, Media, MediaFile, can_browse};
use serde_json::{Value, json};

use crate::{
    Api,
    caller::Caller,
    content::{Details, Page, cut, details, local_id},
    problem::Result,
};

pub(crate) async fn terms(
    State(api): State<Api>,
    caller: Caller,
    Path(vocabulary): Path<String>,
    page: Result<Query<Page>, QueryRejection>,
) -> Result<Json<Value>> {
    caller.require(&ACCESS_CONTENT)?;
    let vocabulary = api.content.vocabulary(&vocabulary).await?;
    let Query(page) = page?;
    let mut terms = api.content.terms(&vocabulary.id).await?;
    terms.sort_by_key(|term| term.id);
    terms.retain(|term| page.cursor().is_none_or(|cursor| term.id.0 > cursor));
    let next_cursor = cut(&mut terms, page.limit()?, |term| term.id.0);
    let ids: Vec<_> = terms.iter().map(|term| term.id).collect();
    let details = details(&api.db, &ids).await?;
    let data: Vec<_> = terms
        .iter()
        .filter_map(|term| {
            let uuid = &details.get(&term.id)?.uuid;
            Some(json!({ "id": uuid, "name": term.name, "url": term.url() }))
        })
        .collect();
    Ok(Json(json!({ "data": data, "next_cursor": next_cursor })))
}

pub(crate) fn represent(media: &Media, details: &Details, styles: &[ImageStyle]) -> Value {
    let (kind, alt, width, height) = match &media.file {
        MediaFile::Image { alt, width, height } => ("image", Some(alt), Some(width), Some(height)),
        MediaFile::Document => ("document", None, None, None),
    };
    let styles: serde_json::Map<_, _> = styles
        .iter()
        .filter_map(|style| Some((style.id.clone(), json!(media.style_url(style)?))))
        .collect();
    json!({
        "id": details.uuid,
        "kind": kind,
        "name": media.name,
        "url": media.url(),
        "bytes": media.bytes,
        "alt": alt,
        "width": width,
        "height": height,
        "styles": styles,
    })
}

/// Everything in the library, including files that are not published yet.
pub(crate) async fn media_list(
    State(api): State<Api>,
    caller: Caller,
    page: Result<Query<Page>, QueryRejection>,
) -> Result<Json<Value>> {
    if !can_browse(&caller.permissions) {
        return Err(caller.denied());
    }
    let Query(page) = page?;
    let limit = page.limit()?;
    let mut ids = sqlx::query_scalar!(
        "SELECT id FROM entity
        WHERE entity_type = 'media' AND ($1::bigint IS NULL OR id < $1)
        ORDER BY id DESC LIMIT $2",
        page.cursor(),
        limit as i64 + 1
    )
    .fetch_all(&api.db)
    .await?;
    let next_cursor = cut(&mut ids, limit, |id| *id);
    let ids: Vec<_> = ids.into_iter().map(EntityId).collect();
    let details = details(&api.db, &ids).await?;
    let media = api.media.by_ids(&ids).await?;
    let styles = api.media.styles().await?;
    let data: Vec<_> = media
        .iter()
        .filter_map(|item| Some(represent(item, details.get(&item.id)?, &styles)))
        .collect();
    Ok(Json(json!({ "data": data, "next_cursor": next_cursor })))
}

/// One file. Like its link, its ID cannot be guessed.
pub(crate) async fn media(
    State(api): State<Api>,
    caller: Caller,
    Path(id): Path<String>,
) -> Result<Json<Value>> {
    caller.require(&ACCESS_CONTENT)?;
    let media = api.media.get(local_id(&api.db, &id).await?).await?;
    let details = details(&api.db, &[media.id]).await?;
    let details = details
        .get(&media.id)
        .ok_or_else(crate::problem::Problem::not_found)?;
    let styles = api.media.styles().await?;
    Ok(Json(represent(&media, details, &styles)))
}
