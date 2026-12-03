use std::{
    collections::{HashMap, HashSet},
    sync::LazyLock,
};

use ammonia::Builder;
use serde::{Deserialize, Serialize};

static FORMATTING: LazyLock<Builder<'static>> = LazyLock::new(|| {
    let mut builder = Builder::empty();
    builder
        .tags(HashSet::from([
            "a",
            "blockquote",
            "br",
            "code",
            "em",
            "h2",
            "h3",
            "h4",
            "hr",
            "li",
            "ol",
            "p",
            "pre",
            "s",
            "strong",
            "u",
            "ul",
        ]))
        .clean_content_tags(HashSet::from(["script", "style"]))
        .tag_attributes(HashMap::from([("a", HashSet::from(["href"]))]))
        .url_schemes(HashSet::from(["http", "https", "mailto", "tel"]))
        .link_rel(Some("noopener noreferrer"));
    builder
});

/// Formatted text that is safe to show. Anything else is removed when it is
/// created, including when it is read from a request or the database.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "String")]
pub struct Html(String);

impl Html {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Whether there is no text in it.
    pub fn is_blank(&self) -> bool {
        let text = Builder::empty().clean(&self.0).to_string();
        text.replace("&nbsp;", " ").trim().is_empty()
    }
}

impl From<String> for Html {
    fn from(html: String) -> Self {
        Self(FORMATTING.clean(&html).to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clean(html: &str) -> String {
        Html::from(html.to_owned()).0
    }

    #[test]
    fn formatting_is_kept() {
        let html =
            "<h2>Title</h2><p>Some <strong>bold</strong> text<br>here</p><ul><li>a</li></ul>";
        assert_eq!(clean(html), html);
        let link = clean(r#"<a href="/about">About</a>"#);
        assert_eq!(
            link,
            r#"<a href="/about" rel="noopener noreferrer">About</a>"#
        );
        assert_eq!(clean(&link), link);
    }

    #[test]
    fn anything_that_could_run_code_is_removed() {
        for html in [
            "<script>alert(1)</script>",
            "<img src=x onerror=alert(1)>",
            r#"<p onclick="alert(1)" style="position:fixed">x</p>"#,
            r#"<a href="javascript:alert(1)">x</a>"#,
            r#"<a href="java&#10;script:alert(1)">x</a>"#,
            r#"<a href="data:text/html,<script>alert(1)</script>">x</a>"#,
            "<svg><style><img src=x onerror=alert(1)></style></svg>",
            r#"<iframe src="https://evil.example"></iframe>"#,
            "<form action=https://evil.example><input name=password></form>",
        ] {
            let cleaned = clean(html);
            for unsafe_part in ["alert", "style", "evil", "<img", "<input", "onerror"] {
                assert!(!cleaned.contains(unsafe_part), "{html} became {cleaned}");
            }
        }
    }

    #[test]
    fn reading_json_cleans_it() {
        let html: Html = serde_json::from_str(r#""<p>Hi<script>alert(1)</script></p>""#).unwrap();
        assert_eq!(serde_json::to_string(&html).unwrap(), r#""<p>Hi</p>""#);
    }

    #[test]
    fn empty_formatting_is_blank() {
        assert!(Html::from("<p></p><p>&nbsp;<br></p>".to_owned()).is_blank());
        assert!(!Html::from("<p>x</p>".to_owned()).is_blank());
    }
}
