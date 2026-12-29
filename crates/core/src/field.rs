use serde::{Deserialize, Serialize};

use time::{Date, PrimitiveDateTime, format_description::FormatItem, macros::format_description};

use crate::{EntityId, Html, Plugin, Result};

const DATE: &[FormatItem<'static>] = format_description!("[year]-[month]-[day]");
const DATE_TIME: &[FormatItem<'static>] =
    format_description!("[year]-[month]-[day]T[hour]:[minute]:[second]Z");

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum FieldValue {
    Text(String),
    Html(Html),
    Int(i64),
    Float(f64),
    Bool(bool),
    Ref(EntityId),
    /// A day, as `2026-12-04`.
    Date(String),
    /// A moment in UTC, as `2026-12-04T10:30:00Z`.
    DateTime(String),
    Link(LinkValue),
    /// What search engines and social sites are told about a page.
    Meta(MetaValue),
}

/// An address, and the words to show for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkValue {
    pub url: String,
    pub title: String,
}

/// Overrides for a page's title and description, for search engines and
/// social sites. Empty parts fall back to the content's own.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetaValue {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub description: String,
    /// Asks search engines to leave the page out, and keeps it out of the sitemap.
    #[serde(default)]
    pub noindex: bool,
}

impl MetaValue {
    pub const MAX_TITLE: usize = 70;
    pub const MAX_DESCRIPTION: usize = 200;

    /// Whether the texts are short enough and on one line.
    pub fn is_valid(&self) -> bool {
        self.title.chars().count() <= Self::MAX_TITLE
            && self.description.chars().count() <= Self::MAX_DESCRIPTION
            && !self.title.contains(['\n', '\r'])
            && !self.description.contains(['\n', '\r'])
    }
}

/// Whether the text is a real day, written exactly as `2026-12-04`. Because
/// the format is fixed, dates sort as text.
pub fn is_date(text: &str) -> bool {
    // The year has four digits, without a sign.
    text.starts_with(|c: char| c.is_ascii_digit())
        && Date::parse(text, DATE)
            .is_ok_and(|date| date.format(DATE).is_ok_and(|exact| exact == text))
}

/// Whether the text is a real moment in UTC, written exactly as
/// `2026-12-04T10:30:00Z`.
pub fn is_date_time(text: &str) -> bool {
    text.starts_with(|c: char| c.is_ascii_digit())
        && PrimitiveDateTime::parse(text, DATE_TIME)
            .is_ok_and(|time| time.format(DATE_TIME).is_ok_and(|exact| exact == text))
}

/// Whether the address leads to a page, and cannot run code.
pub fn is_safe_url(url: &str) -> bool {
    let is_path = url.starts_with('/') && !url.starts_with("//") && !url.contains('\\');
    let schemes = ["https://", "http://", "mailto:", "tel:"];
    let is_address = schemes
        .iter()
        .any(|scheme| url.len() > scheme.len() && url.starts_with(scheme));
    (is_path || is_address) && !url.contains(|c: char| c.is_whitespace() || c.is_control())
}

impl FieldValue {
    /// Whether this is text with nothing in it.
    pub fn is_blank(&self) -> bool {
        match self {
            Self::Text(text) => text.trim().is_empty(),
            Self::Html(html) => html.is_blank(),
            Self::Date(text) | Self::DateTime(text) => text.trim().is_empty(),
            Self::Link(link) => link.url.trim().is_empty(),
            Self::Meta(meta) => {
                meta.title.trim().is_empty() && meta.description.trim().is_empty() && !meta.noindex
            }
            _ => false,
        }
    }
}

/// A kind of field that site builders can add to content.
pub trait FieldType: Plugin {
    fn validate(&self, value: &FieldValue) -> Result<()>;
    /// Svelte component that edits the value.
    fn widget(&self) -> &str;
    /// Svelte component that displays the value.
    fn formatter(&self) -> &str;
    /// The text of the value that visitors can search for. Most types have
    /// none.
    fn search_text(&self, _value: &FieldValue) -> Option<String> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stored_json_keeps_the_value_type() {
        let values = vec![
            FieldValue::Text("5".into()),
            FieldValue::Html("<p>5</p>".to_owned().into()),
            FieldValue::Int(5),
            FieldValue::Float(5.0),
            FieldValue::Bool(true),
            FieldValue::Ref(EntityId(5)),
            FieldValue::Date("2026-12-04".into()),
            FieldValue::DateTime("2026-12-04T10:30:00Z".into()),
            FieldValue::Link(LinkValue {
                url: "https://example.com".into(),
                title: "Docs".into(),
            }),
        ];
        let json = serde_json::to_string(&values).unwrap();
        assert!(json.contains(r#"{"type":"ref","value":5}"#));
        assert!(json.contains(r#"{"type":"date","value":"2026-12-04"}"#));
        assert!(json.contains(r#"{"type":"date_time","value":"2026-12-04T10:30:00Z"}"#));
        assert!(
            json.contains(
                r#"{"type":"link","value":{"url":"https://example.com","title":"Docs"}}"#
            )
        );
        assert_eq!(
            serde_json::from_str::<Vec<FieldValue>>(&json).unwrap(),
            values
        );
    }

    #[test]
    fn dates_have_to_exist_and_have_the_exact_format() {
        for date in ["2026-12-04", "2024-02-29"] {
            assert!(is_date(date), "{date}");
        }
        for date in [
            "",
            "2026-02-30",
            "2026-13-01",
            "2026-2-3",
            "26-12-04",
            "2026-12-04 ",
            "2026-12-04T10:30:00Z",
        ] {
            assert!(!is_date(date), "{date}");
        }
        assert!(!is_date("-0001-01-01"));
        assert!(!is_date_time("-0001-01-01T00:00:00Z"));
        assert!(is_date_time("2026-12-04T10:30:00Z"));
        for time in [
            "",
            "2026-12-04",
            "2026-02-30T10:30:00Z",
            "2026-12-04T24:00:00Z",
            "2026-12-04T10:30:00",
            "2026-12-04T10:30:00+01:00",
            "2026-12-04 10:30:00Z",
        ] {
            assert!(!is_date_time(time), "{time}");
        }
    }

    #[test]
    fn links_cannot_run_code_or_hide_where_they_lead() {
        for url in [
            "/",
            "/about?x=1#top",
            "https://example.com",
            "mailto:a@example.com",
        ] {
            assert!(is_safe_url(url), "{url}");
        }
        for url in [
            "",
            "about",
            "//evil.example",
            "/\\evil.example",
            "javascript:alert(1)",
            "/a\tb",
            " https://example.com",
            "https://",
            "data:text/html,x",
        ] {
            assert!(!is_safe_url(url), "{url}");
        }
    }
}
