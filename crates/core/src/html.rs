use std::{
    collections::{HashMap, HashSet},
    sync::LazyLock,
};

use ammonia::Builder;
use serde::{Deserialize, Serialize};

use crate::EntityId;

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
            "img",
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
        .tag_attributes(HashMap::from([
            ("a", HashSet::from(["href"])),
            ("img", HashSet::from(["data-media"])),
        ]))
        .attribute_filter(|_, attribute, value| match attribute {
            "data-media" => value.parse::<u32>().ok().map(|id| id.to_string().into()),
            _ => Some(value.into()),
        })
        .url_schemes(HashSet::from(["http", "https", "mailto", "tel"]))
        .link_rel(Some("noopener noreferrer"));
    builder
});

/// How images from the media library are stored, up to their ID. Text cannot
/// contain this, because its `<` is always escaped.
const IMAGE: &str = "<img data-media=\"";

/// Formatted text that is safe to show. Anything else is removed when it is
/// created, including when it is read from a request or the database.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "String")]
pub struct Html(String);

impl Html {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The images from the media library that are in it.
    pub fn images(&self) -> impl Iterator<Item = EntityId> {
        let after_images = self.0.split(IMAGE).skip(1);
        after_images.filter_map(|rest| rest.split_once('"')?.0.parse().ok().map(EntityId))
    }

    /// Puts in the HTML for each image. Images without any are left out.
    pub fn fill_images(&self, image: impl Fn(EntityId) -> Option<String>) -> String {
        let mut parts = self.0.split(IMAGE);
        let mut html = parts.next().unwrap_or_default().to_owned();
        for part in parts {
            if let Some((id, rest)) = part.split_once("\">") {
                html.extend(id.parse().ok().and_then(|id| image(EntityId(id))));
                html.push_str(rest);
            }
        }
        html
    }

    /// Whether there is no text or image in it.
    pub fn is_blank(&self) -> bool {
        if self.images().next().is_some() {
            return false;
        }
        let text = Builder::empty().clean(&self.0).to_string();
        text.replace("&nbsp;", " ").trim().is_empty()
    }

    /// The text without tags, for searching. Blocks and line breaks become
    /// spaces so that words do not run together, and entities are decoded.
    pub fn text(&self) -> String {
        let mut html = self.0.clone();
        for tag in [
            "<br>",
            "<br/>",
            "</p>",
            "</li>",
            "</h2>",
            "</h3>",
            "</h4>",
            "</blockquote>",
            "</pre>",
            "<hr>",
        ] {
            html = html.replace(tag, &format!("{tag} "));
        }
        let text = Builder::empty().clean(&html).to_string();
        let text = text
            .replace("&nbsp;", " ")
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&quot;", "\"")
            .replace("&#39;", "'")
            .replace("&amp;", "&");
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    }
}

impl From<String> for Html {
    fn from(html: String) -> Self {
        // What is left of images that are not from the media library.
        Self(FORMATTING.clean(&html).to_string().replace("<img>", ""))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clean(html: &str) -> String {
        Html::from(html.to_owned()).0
    }

    #[test]
    fn text_has_no_tags_and_keeps_words_apart() {
        let html = Html::from(
            "<p>Fish &amp; chips</p><p>Next<br>line</p><ul><li>a</li><li>b</li></ul>".to_owned(),
        );
        assert_eq!(html.text(), "Fish & chips Next line a b");
        let escaped = Html::from("<p>1 &lt; 2 and &lt;script&gt;</p>".to_owned());
        assert_eq!(escaped.text(), "1 < 2 and <script>");
        let script = Html::from("<p>a</p><script>alert(1)</script>".to_owned());
        assert_eq!(script.text(), "a");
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
    fn only_images_from_the_library_are_kept() {
        let image = r#"<img data-media="12">"#;
        let html = Html::from(format!(
            r#"<p>a</p>{image}<img src="https://evil.example/x.png"><img data-media="x">
            <img data-media="3" src="https://evil.example/x.png" onerror="alert(1)">"#
        ));
        assert!(!html.as_str().contains("evil") && !html.as_str().contains("alert"));
        assert_eq!(
            html.images().collect::<Vec<_>>(),
            [EntityId(12), EntityId(3)]
        );
        assert!(!Html::from(image.to_owned()).is_blank());

        let filled = html.fill_images(|id| (id == EntityId(12)).then(|| "[fjord]".to_owned()));
        assert_eq!(
            filled.split_whitespace().collect::<String>(),
            "<p>a</p>[fjord]"
        );
        let text = Html::from(r#"<p>&lt;img data-media="5"&gt;</p>"#.to_owned());
        assert_eq!(text.images().count(), 0);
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
