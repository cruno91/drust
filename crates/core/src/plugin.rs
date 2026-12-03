use std::{collections::BTreeMap, sync::Arc};

use crate::{Error, Result};

pub trait Plugin: Send + Sync {
    fn id(&self) -> &str;
    fn label(&self) -> &str;
}

/// Plugins of one kind, registered at startup. For example,
/// `PluginRegistry<dyn FieldType>` holds every field type.
pub struct PluginRegistry<P: ?Sized> {
    plugins: BTreeMap<String, Arc<P>>,
}

impl<P: ?Sized> Default for PluginRegistry<P> {
    fn default() -> Self {
        Self {
            plugins: BTreeMap::new(),
        }
    }
}

impl<P: Plugin + ?Sized> PluginRegistry<P> {
    pub fn register(&mut self, plugin: Arc<P>) -> Result<()> {
        let id = plugin.id().to_owned();
        if self.plugins.contains_key(&id) {
            return Err(Error::DuplicatePlugin(id));
        }
        self.plugins.insert(id, plugin);
        Ok(())
    }

    pub fn get(&self, id: &str) -> Option<&Arc<P>> {
        self.plugins.get(id)
    }

    pub fn iter(&self) -> impl Iterator<Item = &Arc<P>> {
        self.plugins.values()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FieldType, FieldValue};

    struct Text(&'static str);

    impl Plugin for Text {
        fn id(&self) -> &str {
            "text"
        }
        fn label(&self) -> &str {
            self.0
        }
    }

    impl FieldType for Text {
        fn validate(&self, value: &FieldValue) -> Result<()> {
            match value {
                FieldValue::Text(_) => Ok(()),
                _ => Err(Error::InvalidField("expected text".into())),
            }
        }
        fn widget(&self) -> &str {
            "TextInput"
        }
        fn formatter(&self) -> &str {
            "Text"
        }
    }

    #[test]
    fn duplicate_ids_are_rejected_and_keep_the_original() {
        let mut registry = PluginRegistry::<dyn FieldType>::default();
        registry.register(Arc::new(Text("first"))).unwrap();
        assert!(matches!(
            registry.register(Arc::new(Text("second"))),
            Err(Error::DuplicatePlugin(id)) if id == "text"
        ));
        let text = registry.get("text").unwrap();
        assert_eq!(text.label(), "first");
        assert!(text.validate(&FieldValue::Int(1)).is_err());
    }
}
