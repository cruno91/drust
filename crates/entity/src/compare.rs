//! What differs between two versions of a node.

use rustpal_core::FieldValue;
use serde::Serialize;
use similar::{ChangeTag, TextDiff};

use crate::{ContentType, Node};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DiffKind {
    Same,
    Added,
    Removed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DiffLine {
    pub kind: DiffKind,
    pub text: String,
}

/// One thing that can differ: the title, the path or a field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FieldDiff {
    pub name: String,
    pub label: String,
    pub changed: bool,
    pub lines: Vec<DiffLine>,
}

/// Turns sanitised HTML into plain lines of text.
fn plain(html: &str) -> String {
    let mut text = String::new();
    let mut tag = String::new();
    let mut in_tag = false;
    for c in html.chars() {
        match (in_tag, c) {
            (false, '<') => {
                in_tag = true;
                tag.clear();
            }
            (true, '>') => {
                in_tag = false;
                let name = tag
                    .trim_start_matches('/')
                    .split(|c: char| c.is_whitespace() || c == '/')
                    .next()
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if matches!(
                    name.as_str(),
                    "p" | "br"
                        | "li"
                        | "h1"
                        | "h2"
                        | "h3"
                        | "h4"
                        | "h5"
                        | "h6"
                        | "blockquote"
                        | "pre"
                        | "tr"
                        | "div"
                        | "ul"
                        | "ol"
                ) && !text.ends_with('\n')
                {
                    text.push('\n');
                }
            }
            (true, c) => tag.push(c),
            (false, c) => text.push(c),
        }
    }
    text.replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

/// How a value reads in a comparison. `reference` names what a reference
/// points to, for the caller to decide what may be shown.
fn render(value: &FieldValue, reference: &dyn Fn(i64) -> String) -> String {
    match value {
        FieldValue::Text(text) | FieldValue::Date(text) | FieldValue::DateTime(text) => {
            text.clone()
        }
        FieldValue::Html(html) => plain(html.as_str()),
        FieldValue::Int(number) => number.to_string(),
        FieldValue::Float(number) => number.to_string(),
        FieldValue::Bool(true) => "Yes".to_owned(),
        FieldValue::Bool(false) => "No".to_owned(),
        FieldValue::Ref(id) => reference(id.0),
        FieldValue::Link(link) if link.title.is_empty() => link.url.clone(),
        FieldValue::Link(link) => format!("{} ({})", link.title, link.url),
        FieldValue::Meta(meta) => {
            let hidden = if meta.noindex {
                "\nLeft out of search engines"
            } else {
                ""
            };
            format!("{}\n{}{hidden}", meta.title, meta.description)
        }
    }
}

fn lines_of(values: &[String]) -> String {
    values
        .iter()
        .flat_map(|value| value.lines())
        .collect::<Vec<_>>()
        .join("\n")
}

fn diff(name: &str, label: &str, before: &str, after: &str) -> FieldDiff {
    let lines = TextDiff::from_lines(before, after)
        .iter_all_changes()
        .map(|change| DiffLine {
            kind: match change.tag() {
                ChangeTag::Equal => DiffKind::Same,
                ChangeTag::Insert => DiffKind::Added,
                ChangeTag::Delete => DiffKind::Removed,
            },
            text: change.value().trim_end_matches('\n').to_owned(),
        })
        .collect();
    FieldDiff {
        name: name.to_owned(),
        label: label.to_owned(),
        changed: before != after,
        lines,
    }
}

/// The title, the path and every field of the type, with the lines that
/// differ between `before` and `after`.
pub fn compare(
    content_type: &ContentType,
    before: &Node,
    after: &Node,
    reference: &dyn Fn(i64) -> String,
) -> Vec<FieldDiff> {
    let path = |node: &Node| node.alias.clone().unwrap_or_default();
    let mut diffs = vec![
        diff("title", "Title", &before.title, &after.title),
        diff("alias", "Path", &path(before), &path(after)),
    ];
    for field in &content_type.fields {
        let read = |node: &Node| {
            let values: Vec<_> = node
                .fields
                .get(&field.name)
                .into_iter()
                .flatten()
                .map(|value| render(value, reference))
                .collect();
            lines_of(&values)
        };
        diffs.push(diff(&field.name, &field.label, &read(before), &read(after)));
    }
    diffs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_reads_as_lines_of_text() {
        assert_eq!(
            plain("<p>One &amp; two</p><ul><li>a</li><li>b</li></ul>"),
            "One & two\na\nb"
        );
    }

    #[test]
    fn lines_say_what_was_added_and_removed() {
        let result = diff("title", "Title", "a\nb", "a\nc");
        assert!(result.changed);
        let kinds: Vec<_> = result.lines.iter().map(|line| line.kind).collect();
        assert_eq!(kinds, [DiffKind::Same, DiffKind::Removed, DiffKind::Added]);
    }

    #[test]
    fn equal_text_is_not_changed() {
        assert!(!diff("a", "A", "same", "same").changed);
    }
}
