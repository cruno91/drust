//! `sitemap.xml`, `robots.txt` and the tags in the head of a page.

use axum::{
    extract::{Path, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use rustpal_auth::{Account, AccountPermissions, Roles};
use rustpal_core::CacheMetadata;
use rustpal_entity::{ACCESS_CONTENT, Head, NODE_LIST_TAG};
use rustpal_layout::Site;
use serde_json::{Value, json};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

use crate::{App, Error, Result};

/// The most addresses in one sitemap file, as search engines allow.
pub(crate) const SITEMAP_LIMIT: i64 = 50_000;

/// Turns text into what can go between tags, or in a quoted attribute.
pub(crate) fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('\'', "&#39;")
}

/// Makes the head of a page for search engines available to `respond`.
pub(crate) fn head_json(head: &Head) -> Value {
    json!({
        "title": head.title,
        "shareTitle": head.share_title,
        "description": head.description,
        "canonical": head.canonical,
        "siteName": head.site_name,
        "image": head.image,
        "noindex": head.noindex,
    })
}

/// The tags for `page["head"]`, which are written in the page's `<head>`.
pub(crate) fn head_tags(head: &Value) -> String {
    let text = |key: &str| head[key].as_str().filter(|text| !text.is_empty());
    let mut tags = String::new();
    if let Some(title) = text("title") {
        tags.push_str(&format!("<title>{}</title>\n", escape(title)));
    }
    let mut meta = |attribute: &str, name: &str, value: &str| {
        tags.push_str(&format!(
            "<meta {attribute}=\"{name}\" content=\"{}\">\n",
            escape(value)
        ));
    };
    if let Some(description) = text("description") {
        meta("name", "description", description);
        meta("property", "og:description", description);
    }
    if head["noindex"].as_bool() == Some(true) {
        meta("name", "robots", "noindex");
    }
    if let Some(title) = text("shareTitle") {
        meta("property", "og:title", title);
    }
    meta("property", "og:type", "article");
    if let Some(name) = text("siteName") {
        meta("property", "og:site_name", name);
    }
    if let Some(url) = text("canonical") {
        meta("property", "og:url", url);
    }
    if let Some(image) = text("image") {
        meta("property", "og:image", image);
    }
    meta(
        "name",
        "twitter:card",
        if text("image").is_some() {
            "summary_large_image"
        } else {
            "summary"
        },
    );
    if let Some(url) = text("canonical") {
        tags.push_str(&format!(
            "<link rel=\"canonical\" href=\"{}\">\n",
            escape(url)
        ));
    }
    tags
}

fn xml(body: String, cache: CacheMetadata) -> Response {
    let mut response = (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "application/xml; charset=utf-8")],
        body,
    )
        .into_response();
    response.extensions_mut().insert(cache);
    response
}

/// The content types whose pages the sitemap lists, and what the list depends
/// on. Only what anonymous visitors may view is listed, whoever asks.
async fn listed_types(app: &App) -> Result<(Vec<String>, CacheMetadata)> {
    let roles = Roles::load(&mut *app.db.acquire().await?).await?;
    let permissions = roles.permissions_for(&Account::anonymous());
    let mut cache = AccountPermissions::cache_metadata().with_tag(NODE_LIST_TAG);
    let types = app.content.types().await?;
    for content_type in &types {
        cache = cache.with_tag(content_type.cache_tag());
    }
    let types = if permissions.check(&ACCESS_CONTENT).is_allowed() {
        types
            .into_iter()
            .filter(|content_type| content_type.seo.in_sitemap)
            .map(|content_type| content_type.id)
            .collect()
    } else {
        vec![]
    };
    Ok((types, cache))
}

fn address(app: &App, path: &str) -> String {
    format!("{}{path}", app.site_url.trim_end_matches('/'))
}

fn moment(seconds: i64) -> String {
    OffsetDateTime::from_unix_timestamp(seconds)
        .ok()
        .and_then(|time| time.format(&Rfc3339).ok())
        .unwrap_or_default()
}

const HEADER: &str = r#"<?xml version="1.0" encoding="UTF-8"?>"#;
const NAMESPACE: &str = "http://www.sitemaps.org/schemas/sitemap/0.9";

/// The sitemap, or a list of sitemaps when there are too many pages for one.
pub(crate) async fn sitemap(State(app): State<App>) -> Result<Response> {
    let (types, cache) = listed_types(&app).await?;
    let total = app.content.sitemap_count(&types).await?;
    if total <= app.sitemap_size {
        return page(&app, &types, cache, 0).await;
    }
    let files = (total + app.sitemap_size - 1) / app.sitemap_size;
    let mut body = format!("{HEADER}\n<sitemapindex xmlns=\"{NAMESPACE}\">\n");
    for number in 1..=files {
        body.push_str(&format!(
            "<sitemap><loc>{}</loc></sitemap>\n",
            escape(&address(&app, &format!("/sitemap/{number}.xml")))
        ));
    }
    body.push_str("</sitemapindex>\n");
    Ok(xml(body, cache))
}

/// One of the files that the sitemap list leads to, `/sitemap/2.xml`.
pub(crate) async fn sitemap_file(
    State(app): State<App>,
    Path(file): Path<String>,
) -> Result<Response> {
    let number: i64 = file
        .strip_suffix(".xml")
        .and_then(|number| number.parse().ok())
        .ok_or(Error::NotFound)?;
    let (types, cache) = listed_types(&app).await?;
    let total = app.content.sitemap_count(&types).await?;
    // Without a list, there is only the one sitemap.
    let start = (number - 1).checked_mul(app.sitemap_size);
    if number < 1 || start.is_none_or(|start| start >= total) || total <= app.sitemap_size {
        return Err(Error::NotFound);
    }
    page(&app, &types, cache, number - 1).await
}

async fn page(app: &App, types: &[String], cache: CacheMetadata, index: i64) -> Result<Response> {
    let offset = index.checked_mul(app.sitemap_size).ok_or(Error::NotFound)?;
    let entries = app
        .content
        .sitemap_entries(types, app.sitemap_size, offset)
        .await?;
    let mut body = format!("{HEADER}\n<urlset xmlns=\"{NAMESPACE}\">\n");
    for entry in entries {
        body.push_str(&format!(
            "<url><loc>{}</loc><lastmod>{}</lastmod></url>\n",
            escape(&address(app, &entry.path)),
            moment(entry.modified)
        ));
    }
    body.push_str("</urlset>\n");
    Ok(xml(body, cache))
}

/// Tells crawlers where not to go, and where the sitemap is.
pub(crate) async fn robots(State(app): State<App>) -> Response {
    let body = format!(
        "User-agent: *\nDisallow: /admin/\nDisallow: /user/\nDisallow: /api/\nDisallow: /node/add\n\nSitemap: {}\n",
        address(&app, "/sitemap.xml")
    );
    let mut response = (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
        body,
    )
        .into_response();
    response
        .extensions_mut()
        .insert(CacheMetadata::default().with_tag(Site::CACHE_TAG));
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_in_tags_cannot_break_out() {
        let head = json!({
            "title": "\"><script>alert(1)</script>",
            "description": "a & b <i>",
            "canonical": "https://x.test/a\"b",
        });
        let tags = head_tags(&head);
        assert!(!tags.contains("<script>"), "{tags}");
        assert!(tags.contains("&quot;&gt;&lt;script&gt;"));
        assert!(tags.contains("a &amp; b &lt;i&gt;"));
    }

    #[test]
    fn a_page_without_an_image_uses_the_small_card() {
        let tags = head_tags(&json!({ "title": "A" }));
        assert!(tags.contains("content=\"summary\""));
    }
}
