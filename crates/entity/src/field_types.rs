use std::sync::Arc;

use rustpal_core::{
    Error, FieldType, FieldValue, Plugin, Result, is_date, is_date_time, is_safe_url,
};

pub(crate) const RICH_TEXT: &str = "rich_text";
// These two are also the types of the entities they refer to.
pub(crate) const TERM: &str = "term";
pub(crate) const MEDIA: &str = "media";
pub(crate) const LIST: &str = "list";
/// Refers to nodes, which are the entities of type `node`.
/// Holds a page's title, description and noindex overrides.
pub(crate) const META: &str = "meta";
pub(crate) const CONTENT: &str = "content";

/// Whether the text looks like one email address. Only mail servers can say
/// more than that.
pub fn is_email(text: &str) -> bool {
    let Some((name, domain)) = text.split_once('@') else {
        return false;
    };
    let labels_ok = domain.split('.').all(|label| {
        !label.is_empty()
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    });
    text.len() <= 254
        && !name.is_empty()
        && name.len() <= 64
        && !name.starts_with('.')
        && !name.ends_with('.')
        && !name.contains("..")
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "!#$%&'*+/=?^_`{|}~.-".contains(c))
        && domain.contains('.')
        && labels_ok
}

struct BuiltIn {
    id: &'static str,
    label: &'static str,
    widget: &'static str,
    formatter: &'static str,
    accepts: fn(&FieldValue) -> bool,
}

impl Plugin for BuiltIn {
    fn id(&self) -> &str {
        self.id
    }
    fn label(&self) -> &str {
        self.label
    }
}

impl BuiltIn {
    /// What to tell people whose value was not accepted.
    fn hint(&self) -> &'static str {
        match self.id {
            "text" => "Enter text on one line.",
            "long_text" => "Enter text.",
            "integer" => "Enter a whole number.",
            "decimal" => "Enter a number.",
            "boolean" => "Choose yes or no.",
            "date" => "Enter a date such as 2026-12-04.",
            "date_time" => "Enter a date and a time.",
            "link" => "Enter an address starting with https:// or /, on one line.",
            "email" => "Enter a valid email address.",
            LIST => "Choose one of the options.",
            RICH_TEXT => "Enter formatted text.",
            _ => "Choose a valid value.",
        }
    }
}

impl FieldType for BuiltIn {
    fn validate(&self, value: &FieldValue) -> Result<()> {
        if (self.accepts)(value) {
            Ok(())
        } else {
            Err(Error::InvalidField(self.hint().into()))
        }
    }
    fn widget(&self) -> &str {
        self.widget
    }
    fn formatter(&self) -> &str {
        self.formatter
    }
    fn search_text(&self, value: &FieldValue) -> Option<String> {
        match (self.id, value) {
            ("text" | "long_text" | "email", FieldValue::Text(text)) => Some(text.clone()),
            (RICH_TEXT, FieldValue::Html(html)) => Some(html.text()),
            ("link", FieldValue::Link(link)) => Some(link.title.clone()),
            _ => None,
        }
    }
}

/// The field types that come with the site.
pub fn built_in() -> Vec<Arc<dyn FieldType>> {
    [
        BuiltIn {
            id: "text",
            label: "Text",
            widget: "TextInput",
            formatter: "Text",
            accepts: |value| matches!(value, FieldValue::Text(text) if !text.contains('\n')),
        },
        BuiltIn {
            id: RICH_TEXT,
            label: "Formatted text",
            widget: "RichText",
            formatter: "Html",
            accepts: |value| matches!(value, FieldValue::Html(_)),
        },
        BuiltIn {
            id: "long_text",
            label: "Long text",
            widget: "TextArea",
            formatter: "Paragraphs",
            accepts: |value| matches!(value, FieldValue::Text(_)),
        },
        BuiltIn {
            id: "integer",
            label: "Whole number",
            widget: "NumberInput",
            formatter: "Text",
            accepts: |value| matches!(value, FieldValue::Int(_)),
        },
        BuiltIn {
            id: TERM,
            label: "Term",
            widget: "TermSelect",
            formatter: "Terms",
            accepts: |value| matches!(value, FieldValue::Ref(_)),
        },
        BuiltIn {
            id: MEDIA,
            label: "Image or file",
            widget: "MediaSelect",
            formatter: "Media",
            accepts: |value| matches!(value, FieldValue::Ref(_)),
        },
        BuiltIn {
            id: "boolean",
            label: "Yes or no",
            widget: "Checkbox",
            formatter: "YesNo",
            accepts: |value| matches!(value, FieldValue::Bool(_)),
        },
        BuiltIn {
            id: "date",
            label: "Date",
            widget: "DateInput",
            formatter: "Date",
            accepts: |value| matches!(value, FieldValue::Date(date) if is_date(date)),
        },
        BuiltIn {
            id: "date_time",
            label: "Date and time",
            widget: "DateTimeInput",
            formatter: "DateTime",
            accepts: |value| matches!(value, FieldValue::DateTime(time) if is_date_time(time)),
        },
        BuiltIn {
            id: "link",
            label: "Link",
            widget: "LinkInput",
            formatter: "Link",
            accepts: |value| {
                matches!(value, FieldValue::Link(link)
                    if is_safe_url(&link.url) && !link.title.contains('\n'))
            },
        },
        BuiltIn {
            id: LIST,
            label: "List of options",
            widget: "Select",
            formatter: "ListLabel",
            accepts: |value| matches!(value, FieldValue::Text(_)),
        },
        BuiltIn {
            id: "email",
            label: "Email address",
            widget: "EmailInput",
            formatter: "Email",
            accepts: |value| matches!(value, FieldValue::Text(text) if is_email(text)),
        },
        BuiltIn {
            id: "decimal",
            label: "Decimal number",
            widget: "DecimalInput",
            formatter: "Number",
            accepts: |value| match value {
                FieldValue::Float(number) => number.is_finite(),
                FieldValue::Int(_) => true,
                _ => false,
            },
        },
        BuiltIn {
            id: META,
            label: "Search and sharing",
            widget: "MetaInput",
            formatter: "Hidden",
            accepts: |value| matches!(value, FieldValue::Meta(meta) if meta.is_valid()),
        },
        BuiltIn {
            id: CONTENT,
            label: "Content reference",
            widget: "ContentSelect",
            formatter: "ContentLinks",
            accepts: |value| matches!(value, FieldValue::Ref(_)),
        },
    ]
    .into_iter()
    .map(|field_type| -> Arc<dyn FieldType> { Arc::new(field_type) })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn email_addresses_need_a_name_and_a_domain() {
        for email in ["a@example.com", "first.last+tag@sub.example.org"] {
            assert!(is_email(email), "{email}");
        }
        for email in [
            "",
            "a",
            "a@",
            "@example.com",
            "a@example",
            "a b@example.com",
            "a@@example.com",
            "a@exa mple.com",
            ".a@example.com",
            "a..b@example.com",
            "a@-example.com",
            "a@example..com",
            "a@example.com\n",
        ] {
            assert!(!is_email(email), "{email}");
        }
    }
}
