use std::sync::Arc;

use async_trait::async_trait;
use rustpal_core::{CacheMetadata, Html, Plugin, PluginRegistry};
use rustpal_entity::{Error, NODE_LIST_TAG, Result};
use rustpal_media::Media;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};

use crate::{BlockContent, BlockType, Layout, Viewer};

pub(crate) fn built_in() -> Result<PluginRegistry<dyn BlockType>> {
    let mut registry = PluginRegistry::<dyn BlockType>::default();
    registry.register(Arc::new(MenuBlock))?;
    registry.register(Arc::new(ViewBlock))?;
    registry.register(Arc::new(TextBlock))?;
    Ok(registry)
}

fn parse<T: DeserializeOwned>(settings: Value) -> Result<T> {
    serde_json::from_value(settings)
        .map_err(|_| Error::invalid("settings", "Fill in the settings."))
}

fn store(settings: &impl Serialize) -> Result<Value> {
    Ok(serde_json::to_value(settings).map_err(rustpal_core::Error::from)?)
}

struct MenuBlock;

#[derive(Serialize, Deserialize)]
struct MenuSettings {
    menu: String,
}

impl Plugin for MenuBlock {
    fn id(&self) -> &str {
        "menu"
    }
    fn label(&self) -> &str {
        "Menu"
    }
}

#[async_trait]
impl BlockType for MenuBlock {
    async fn check(&self, layout: &Layout, settings: Value) -> Result<Value> {
        let settings: MenuSettings = parse(settings)?;
        match layout.menu(&settings.menu).await {
            Ok(_) => store(&settings),
            Err(Error::NotFound) => Err(Error::invalid("menu", "Choose a menu.")),
            Err(error) => Err(error),
        }
    }

    async fn build(
        &self,
        layout: &Layout,
        settings: &Value,
        viewer: Viewer<'_>,
    ) -> Result<BlockContent> {
        let settings: MenuSettings = parse(settings.clone())?;
        let (links, cache) = layout.menu_links(&settings.menu, viewer).await?;
        let props = (!links.is_empty()).then(|| json!({ "links": links }));
        Ok(BlockContent {
            component: "Menu",
            props,
            cache,
        })
    }
}

struct ViewBlock;

#[derive(Serialize, Deserialize)]
struct ViewSettings {
    view: String,
    /// The most results to show.
    limit: u32,
}

impl Plugin for ViewBlock {
    fn id(&self) -> &str {
        "view"
    }
    fn label(&self) -> &str {
        "List from a view"
    }
}

#[async_trait]
impl BlockType for ViewBlock {
    async fn check(&self, layout: &Layout, settings: Value) -> Result<Value> {
        let settings: ViewSettings = parse(settings)?;
        if !(1..=20).contains(&settings.limit) {
            return Err(Error::invalid("limit", "Show 1 to 20 results."));
        }
        match layout.views.get(&settings.view).await {
            Ok(_) => store(&settings),
            Err(Error::NotFound) => Err(Error::invalid("view", "Choose a view.")),
            Err(error) => Err(error),
        }
    }

    async fn build(
        &self,
        layout: &Layout,
        settings: &Value,
        viewer: Viewer<'_>,
    ) -> Result<BlockContent> {
        let settings: ViewSettings = parse(settings.clone())?;
        let mut content = BlockContent {
            component: "View",
            props: None,
            cache: CacheMetadata::default().with_tag(format!("view:{}", settings.view)),
        };
        let mut view = match layout.views.get(&settings.view).await {
            Ok(view) => view,
            Err(Error::NotFound) => return Ok(content),
            Err(error) => return Err(error),
        };
        let access = view.access(viewer.permissions);
        let is_allowed = access.is_allowed();
        content.cache = content.cache.merge(access.cache).with_tag(NODE_LIST_TAG);
        if is_allowed {
            view.page_size = settings.limit;
            let results = layout.views.run(&view, 1).await?;
            let links: Vec<_> = results
                .nodes
                .iter()
                .map(|node| json!({ "label": node.title, "url": node.url() }))
                .collect();
            if !links.is_empty() {
                content.props = Some(json!({ "links": links, "more": view.path }));
            }
        }
        Ok(content)
    }
}

struct TextBlock;

#[derive(Serialize, Deserialize)]
pub(crate) struct TextSettings {
    pub text: Html,
}

impl Plugin for TextBlock {
    fn id(&self) -> &str {
        "text"
    }
    fn label(&self) -> &str {
        "Text"
    }
}

#[async_trait]
impl BlockType for TextBlock {
    async fn check(&self, _: &Layout, settings: Value) -> Result<Value> {
        let settings: TextSettings = parse(settings)?;
        if settings.text.is_blank() {
            return Err(Error::invalid("text", "Enter some text."));
        }
        store(&settings)
    }

    async fn build(
        &self,
        layout: &Layout,
        settings: &Value,
        _: Viewer<'_>,
    ) -> Result<BlockContent> {
        let TextSettings { text } = parse(settings.clone())?;
        let ids: Vec<_> = text.images().collect();
        let media = layout
            .media
            .by_ids(&ids)
            .await
            .map_err(|error| match error {
                rustpal_media::Error::Entity(error) => error,
                error => rustpal_core::Error::Listener(error.into()).into(),
            })?;
        let html = text.fill_images(|id| media.iter().find(|item| item.id == id)?.html());
        let tags = media.iter().map(Media::cache_tag).collect();
        Ok(BlockContent {
            component: "Text",
            props: Some(json!({ "html": html })),
            cache: CacheMetadata {
                tags,
                ..CacheMetadata::default()
            },
        })
    }
}
