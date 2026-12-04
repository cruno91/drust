use std::sync::Arc;

use rustpal_core::{Error, FieldType, FieldValue, Plugin, PluginRegistry, Result};

pub(crate) const RICH_TEXT: &str = "rich_text";
// These two are also the types of the entities they refer to.
pub(crate) const TERM: &str = "term";
pub(crate) const MEDIA: &str = "media";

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

impl FieldType for BuiltIn {
    fn validate(&self, value: &FieldValue) -> Result<()> {
        if (self.accepts)(value) {
            Ok(())
        } else {
            Err(Error::InvalidField(format!(
                "expected {}",
                self.label.to_lowercase()
            )))
        }
    }
    fn widget(&self) -> &str {
        self.widget
    }
    fn formatter(&self) -> &str {
        self.formatter
    }
}

pub(crate) fn built_in() -> Result<PluginRegistry<dyn FieldType>> {
    let mut registry = PluginRegistry::<dyn FieldType>::default();
    for field_type in [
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
    ] {
        registry.register(Arc::new(field_type))?;
    }
    Ok(registry)
}
