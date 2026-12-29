use rustpal_core::{EntityId, FieldValue};
use serde::Serialize;

use crate::{ContentType, Node, field_types::META};

const DESCRIPTION_LENGTH: usize = 160;

/// What goes in the head of a page for search engines and social sites. Plain
/// text: whoever writes it into HTML has to escape it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Head {
    /// What the browser shows on the tab, with the name of the site.
    pub title: String,
    /// The title without the name of the site, for sharing.
    pub share_title: String,
    pub description: Option<String>,
    /// An address, built from the address of the site.
    pub canonical: String,
    pub site_name: String,
    /// An address.
    pub image: Option<String>,
    pub noindex: bool,
}

/// The node's own description of itself, if the editors gave one.
pub fn meta_of(node: &Node, content_type: &ContentType) -> Option<rustpal_core::MetaValue> {
    content_type
        .fields
        .iter()
        .filter(|field| field.field_type == META)
        .find_map(|field| match node.fields.get(&field.name)?.first()? {
            FieldValue::Meta(meta) => Some(meta.clone()),
            _ => None,
        })
}

/// The field that holds an image the head should show, if the type has one
/// and the node has a value.
pub fn image_of(node: &Node, content_type: &ContentType) -> Option<EntityId> {
    let name = content_type.seo.image_field.as_deref()?;
    match node.fields.get(name)?.first()? {
        FieldValue::Ref(id) => Some(*id),
        _ => None,
    }
}

impl Head {
    /// `site_url` is the address of the site, without a closing slash. `image`
    /// is the address of the image of `image_of`, made absolute here if not.
    pub fn for_node(
        node: &Node,
        content_type: &ContentType,
        site_name: &str,
        site_url: &str,
        image: Option<String>,
    ) -> Self {
        let site_url = site_url.trim_end_matches('/');
        let meta = meta_of(node, content_type).unwrap_or_default();
        let share_title = if meta.title.trim().is_empty() {
            node.title.clone()
        } else {
            meta.title.trim().to_owned()
        };
        let description = Some(meta.description.trim().to_owned())
            .filter(|text| !text.is_empty())
            .or_else(|| from_field(node, content_type));
        let image = image.map(|image| {
            if image.starts_with('/') {
                format!("{site_url}{image}")
            } else {
                image
            }
        });
        Self {
            title: if share_title.is_empty() {
                site_name.to_owned()
            } else {
                format!("{share_title} | {site_name}")
            },
            share_title,
            description,
            canonical: format!("{site_url}{}", node.url()),
            site_name: site_name.to_owned(),
            image,
            noindex: meta.noindex,
        }
    }
}

fn from_field(node: &Node, content_type: &ContentType) -> Option<String> {
    let name = content_type.seo.description_field.as_deref()?;
    let text = match node.fields.get(name)?.first()? {
        FieldValue::Text(text) => text.clone(),
        FieldValue::Html(html) => plain_text(html.as_str()),
        _ => return None,
    };
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() {
        return None;
    }
    if text.chars().count() <= DESCRIPTION_LENGTH {
        return Some(text);
    }
    // Cut at a word, so that no word is cut in half.
    let cut: String = text.chars().take(DESCRIPTION_LENGTH - 1).collect();
    let cut = cut
        .rsplit_once(' ')
        .map_or(cut.as_str(), |(words, _)| words);
    Some(format!(
        "{}…",
        cut.trim_end_matches([',', '.', ';', ':', ' '])
    ))
}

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
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use rustpal_core::MetaValue;

    use super::*;
    use crate::{FieldDefinition, SeoSettings};

    fn kind() -> ContentType {
        let field = |name: &str, kind: &str| FieldDefinition {
            name: name.into(),
            label: name.into(),
            field_type: kind.into(),
            ..Default::default()
        };
        ContentType {
            id: "page".into(),
            label: "Page".into(),
            fields: vec![field("body", "rich_text"), field("meta", "meta")],
            seo: SeoSettings {
                description_field: Some("body".into()),
                ..Default::default()
            },
            ..Default::default()
        }
    }

    fn node() -> Node {
        let mut node = Node::new("page", None);
        node.title = "About us".into();
        node.alias = Some("/about".into());
        node.fields.insert(
            "body".into(),
            vec![FieldValue::Html(
                "<p>We make <b>things</b>.</p>".to_owned().into(),
            )],
        );
        node
    }

    #[test]
    fn defaults_come_from_the_title_and_the_description_field() {
        let head = Head::for_node(&node(), &kind(), "Acme", "https://acme.test/", None);
        assert_eq!(head.title, "About us | Acme");
        let text = head.description.unwrap();
        assert!(
            text.starts_with("We make things") && !text.contains('<'),
            "{text}"
        );
        assert_eq!(head.canonical, "https://acme.test/about");
        assert!(!head.noindex);
    }

    #[test]
    fn the_meta_field_overrides_the_defaults() {
        let mut node = node();
        node.fields.insert(
            "meta".into(),
            vec![FieldValue::Meta(MetaValue {
                title: "Who we are".into(),
                description: "Short.".into(),
                noindex: true,
            })],
        );
        let head = Head::for_node(&node, &kind(), "Acme", "https://acme.test", None);
        assert_eq!(head.title, "Who we are | Acme");
        assert_eq!(head.share_title, "Who we are");
        assert_eq!(head.description.as_deref(), Some("Short."));
        assert!(head.noindex);
    }

    #[test]
    fn long_descriptions_are_cut_at_a_word() {
        let mut node = node();
        let words = "word ".repeat(100);
        node.fields
            .insert("body".into(), vec![FieldValue::Html(words.into())]);
        let head = Head::for_node(&node, &kind(), "Acme", "https://acme.test", None);
        let text = head.description.unwrap();
        assert!(
            text.chars().count() <= 160 && text.ends_with("word…"),
            "{text}"
        );
    }

    #[test]
    fn images_get_the_address_of_the_site() {
        let head = Head::for_node(
            &node(),
            &kind(),
            "Acme",
            "https://acme.test",
            Some("/files/a.jpg".into()),
        );
        assert_eq!(head.image.as_deref(), Some("https://acme.test/files/a.jpg"));
    }
}
