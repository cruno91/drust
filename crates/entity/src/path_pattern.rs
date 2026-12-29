use rustpal_core::FieldValue;
use time::OffsetDateTime;

use crate::Node;

/// How the path of content is made from the content, such as
/// `/blog/[year]/[title]`. Parsed once, and never run as a template.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathPattern {
    segments: Vec<Vec<Part>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Part {
    Literal(String),
    Title,
    Type,
    Year,
    Month,
    Day,
    /// The first value of a field of the content.
    Field(String),
}

/// The longest slug that one token adds.
const MAX_SLUG: usize = 100;
const MAX_PATTERN: usize = 200;

/// The fields a pattern uses must be among these kinds.
pub(crate) const TEXT_KINDS: [&str; 5] = ["text", "long_text", "list", "integer", "date"];

impl PathPattern {
    /// Explains in plain words what is wrong with the pattern.
    pub fn parse(text: &str) -> Result<Self, String> {
        if text.len() > MAX_PATTERN || !text.starts_with('/') || text.ends_with('/') {
            return Err(
                "Start the pattern with / and do not end it with one, for example /blog/[year]/[title]."
                    .into(),
            );
        }
        let mut segments = Vec::new();
        for segment in text[1..].split('/') {
            let mut parts = Vec::new();
            let mut rest = segment;
            while !rest.is_empty() {
                if let Some(after) = rest.strip_prefix('[') {
                    let (token, tail) = after
                        .split_once(']')
                        .ok_or("A [ in the pattern has no matching ].")?;
                    parts.push(match token {
                        "title" => Part::Title,
                        "type" => Part::Type,
                        "year" => Part::Year,
                        "month" => Part::Month,
                        "day" => Part::Day,
                        _ => match token.strip_prefix("field:") {
                            Some(name) if !name.is_empty() => Part::Field(name.to_owned()),
                            _ => return Err(format!("[{token}] is not a known token.")),
                        },
                    });
                    rest = tail;
                } else {
                    let end = rest.find('[').unwrap_or(rest.len());
                    let (literal, tail) = rest.split_at(end);
                    if !literal
                        .chars()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "-_.".contains(c))
                    {
                        return Err(
                            "Write fixed parts of the pattern in lower case letters, numbers and hyphens."
                                .into(),
                        );
                    }
                    parts.push(Part::Literal(literal.to_owned()));
                    rest = tail;
                }
            }
            if segment.chars().all(|c| c == '.') {
                return Err("The pattern cannot have a part made only of dots.".into());
            }
            if parts.is_empty() {
                return Err("The pattern cannot have an empty part between slashes.".into());
            }
            segments.push(parts);
        }
        Ok(Self { segments })
    }

    /// The fixed text that the path starts with, such as `/blog` for
    /// `/blog/[year]`, or `None` when it starts with a token.
    pub fn fixed_start(&self) -> Option<String> {
        match self.segments.first()?.first()? {
            Part::Literal(text) => Some(format!("/{text}")),
            _ => None,
        }
    }

    /// The names of the fields the pattern reads.
    pub fn fields(&self) -> impl Iterator<Item = &str> {
        self.segments
            .iter()
            .flatten()
            .filter_map(|part| match part {
                Part::Field(name) => Some(name.as_str()),
                _ => None,
            })
    }

    /// The path for the node, without a number to make it unique. `None` when
    /// nothing is left of it. A part without a value is left out.
    pub fn generate(&self, node: &Node, now: i64) -> Option<String> {
        let time = OffsetDateTime::from_unix_timestamp(node.created.unwrap_or(now))
            .unwrap_or(OffsetDateTime::UNIX_EPOCH);
        let mut path = String::new();
        for segment in &self.segments {
            let mut text = String::new();
            let mut has_value = false;
            for part in segment {
                let value = match part {
                    Part::Literal(literal) => {
                        text.push_str(literal);
                        continue;
                    }
                    Part::Title => slug(&node.title),
                    Part::Type => slug(&node.content_type),
                    Part::Year => format!("{:04}", time.year()),
                    Part::Month => format!("{:02}", u8::from(time.month())),
                    Part::Day => format!("{:02}", time.day()),
                    Part::Field(name) => node
                        .fields
                        .get(name)
                        .and_then(|values| values.first())
                        .and_then(plain)
                        .map(|value| slug(&value))
                        .unwrap_or_default(),
                };
                has_value |= !value.is_empty();
                text.push_str(&value);
            }
            // A part that is only a token with nothing to put there is dropped.
            let only_literals = segment.iter().all(|part| matches!(part, Part::Literal(_)));
            if only_literals || has_value {
                path.push('/');
                path.push_str(&text);
            }
        }
        (!path.is_empty()).then_some(path)
    }
}

fn plain(value: &FieldValue) -> Option<String> {
    match value {
        FieldValue::Text(text) | FieldValue::Date(text) => Some(text.clone()),
        FieldValue::Int(number) => Some(number.to_string()),
        _ => None,
    }
}

/// Lower case letters, numbers and single hyphens, with accents removed.
pub fn slug(text: &str) -> String {
    let mut slug = String::new();
    for c in deunicode::deunicode(text).chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c.to_ascii_lowercase());
        } else if !slug.ends_with('-') && !slug.is_empty() {
            slug.push('-');
        }
    }
    slug.truncate(MAX_SLUG);
    slug.trim_end_matches('-').to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(title: &str) -> Node {
        let mut node = Node::new("blog", None);
        node.title = title.into();
        // 2026-03-05
        node.created = Some(1_772_668_800);
        node
    }

    #[test]
    fn titles_become_plain_lower_case_slugs() {
        assert_eq!(slug("Ærø café!"), "aero-cafe");
        assert_eq!(slug("  --Hello,   World--  "), "hello-world");
        assert_eq!(slug("!!!"), "");
        assert_eq!(slug(&"a".repeat(300)).len(), 100);
    }

    #[test]
    fn a_pattern_makes_the_path_from_the_date_and_title() {
        let pattern = PathPattern::parse("/blog/[year]/[month]-[day]/[title]").unwrap();
        assert_eq!(
            pattern.generate(&node("Ærø café!"), 0).as_deref(),
            Some("/blog/2026/03-05/aero-cafe")
        );
    }

    #[test]
    fn a_field_gives_its_first_value_and_is_left_out_when_empty() {
        let pattern = PathPattern::parse("/[field:topic]/[title]").unwrap();
        let mut node = node("Hi");
        assert_eq!(pattern.generate(&node, 0).as_deref(), Some("/hi"));
        node.fields
            .insert("topic".into(), vec![FieldValue::Text("Rust Lang".into())]);
        assert_eq!(pattern.generate(&node, 0).as_deref(), Some("/rust-lang/hi"));
    }

    #[test]
    fn nothing_is_made_when_the_title_has_no_letters() {
        let pattern = PathPattern::parse("/[title]").unwrap();
        assert_eq!(pattern.generate(&node("???"), 0), None);
    }

    #[test]
    fn patterns_that_could_be_run_as_something_else_are_refused() {
        for bad in [
            "",
            "blog",
            "/blog/",
            "/[title",
            "/[nope]",
            "/[field:]",
            "//x",
            "/Blog",
            "/a b",
            "/{{title}}",
            "/../x",
            "/[title]?x=1",
        ] {
            assert!(PathPattern::parse(bad).is_err(), "{bad}");
        }
    }
}
