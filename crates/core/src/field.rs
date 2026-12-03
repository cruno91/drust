use serde::{Deserialize, Serialize};

use crate::{EntityId, Html, Plugin, Result};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum FieldValue {
    Text(String),
    Html(Html),
    Int(i64),
    Float(f64),
    Bool(bool),
    Ref(EntityId),
}

impl FieldValue {
    /// Whether this is text with nothing in it.
    pub fn is_blank(&self) -> bool {
        match self {
            Self::Text(text) => text.trim().is_empty(),
            Self::Html(html) => html.is_blank(),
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
        ];
        let json = serde_json::to_string(&values).unwrap();
        assert!(json.contains(r#"{"type":"ref","value":5}"#));
        assert_eq!(
            serde_json::from_str::<Vec<FieldValue>>(&json).unwrap(),
            values
        );
    }
}
