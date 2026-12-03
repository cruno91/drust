use crate::{CacheMetadata, Result};

/// Something the frontend can display.
pub trait Renderable {
    /// Name of the Svelte component.
    fn component(&self) -> &str;
    /// Props for the component, as sent to the browser.
    fn props(&self) -> Result<serde_json::Value>;
    fn cache_metadata(&self) -> CacheMetadata;
}
