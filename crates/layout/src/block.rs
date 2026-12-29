use std::collections::BTreeMap;

use async_trait::async_trait;
use rustpal_auth::RoleId;
use rustpal_cache::invalidate;
use rustpal_core::{CacheMetadata, EntityId, Plugin};
use rustpal_entity::{Error, Result, config};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{Known, Layout, Viewer, block_types::TextSettings};

const CONFIG: &str = "blocks";
const CACHE_TAG: &str = "blocks";

/// Something shown around the content of pages.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Block {
    /// Shown above the block, unless it is empty.
    pub title: String,
    pub region: Region,
    /// ID of a registered block type.
    pub block_type: String,
    /// Read by the block type.
    pub settings: Value,
    #[serde(default)]
    pub show: Visibility,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Region {
    Header,
    Sidebar,
    Footer,
}

/// Where a block appears. Anything left empty does not limit it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Visibility {
    /// Paths such as `/about`, or `/news/*` for everything below `/news`.
    pub paths: Vec<String>,
    pub content_types: Vec<String>,
    pub roles: Vec<String>,
}

impl Visibility {
    fn allows(&self, path: &str, viewer: Viewer<'_>) -> bool {
        let matches = |pattern: &String| match pattern.strip_suffix("/*") {
            Some(parent) => path
                .strip_prefix(parent)
                .is_some_and(|rest| rest.starts_with('/')),
            None => pattern == path,
        };
        let roles = || viewer.account.roles().iter().map(RoleId::as_str);
        (self.paths.is_empty() || self.paths.iter().any(matches))
            && (self.roles.is_empty() || roles().any(|role| self.roles.iter().any(|id| id == role)))
    }
}

/// A kind of block.
#[async_trait]
pub trait BlockType: Plugin {
    /// Checks the settings, and returns them as they should be stored.
    fn check(&self, known: &Known, settings: Value) -> Result<Value>;

    async fn build(
        &self,
        layout: &Layout,
        settings: &Value,
        viewer: Viewer<'_>,
    ) -> Result<BlockContent>;
}

/// What is in a block for one viewer.
pub struct BlockContent {
    /// Name of the Svelte component that shows it.
    pub component: &'static str,
    /// `None` if there is nothing to show.
    pub props: Option<Value>,
    pub cache: CacheMetadata,
}

/// A block that is ready to show.
#[derive(Debug, Clone, Serialize)]
pub struct BuiltBlock {
    pub title: String,
    pub region: Region,
    pub component: &'static str,
    pub props: Value,
    /// Content types of the pages it appears on, or empty for every page.
    #[serde(skip)]
    pub content_types: Vec<String>,
}

impl Block {
    /// Images from the media library in the block's text.
    pub fn images(&self) -> Vec<EntityId> {
        serde_json::from_value::<TextSettings>(self.settings.clone())
            .map(|settings| settings.text.images().collect())
            .unwrap_or_default()
    }
}

impl Layout {
    pub async fn blocks(&self) -> Result<Vec<Block>> {
        Ok(config::get(&self.db, CONFIG).await?.unwrap_or_default())
    }

    /// Content types and roles in the visibility of blocks that do not exist,
    /// by form field.
    pub fn unknown_visibility(
        blocks: &[Block],
        content_types: &[&str],
        roles: &[&str],
    ) -> BTreeMap<String, String> {
        let mut errors = BTreeMap::new();
        for (index, block) in blocks.iter().enumerate() {
            let wrong_type =
                (block.show.content_types.iter()).any(|id| !content_types.contains(&id.as_str()));
            if wrong_type {
                errors.insert(
                    format!("blocks.{index}.content_types"),
                    "Choose content types that exist.".to_owned(),
                );
            }
            let wrong_role = block
                .show
                .roles
                .iter()
                .any(|id| !roles.contains(&id.as_str()));
            if wrong_role {
                errors.insert(
                    format!("blocks.{index}.roles"),
                    "Choose roles that exist.".to_owned(),
                );
            }
        }
        errors
    }

    /// Cleans the settings of blocks. Returns what is wrong, by form field.
    pub fn check_blocks(&self, blocks: &mut [Block], known: &Known) -> BTreeMap<String, String> {
        let mut errors = BTreeMap::new();
        for (index, block) in blocks.iter_mut().enumerate() {
            if !block.show.paths.iter().all(|path| path.starts_with('/')) {
                errors.insert(
                    format!("blocks.{index}.paths"),
                    "Start each path with /.".into(),
                );
            }
            let Some(block_type) = self.block_types.get(&block.block_type) else {
                errors.insert(format!("blocks.{index}.settings"), "Choose a type.".into());
                continue;
            };
            match block_type.check(known, block.settings.take()) {
                Ok(settings) => block.settings = settings,
                Err(error) => {
                    errors.insert(format!("blocks.{index}.settings"), error.to_string());
                }
            }
        }
        errors
    }

    /// Changes all blocks. `original` is the version that was edited.
    pub async fn save_blocks(&self, original: &Vec<Block>, mut blocks: Vec<Block>) -> Result<()> {
        let errors = self.check_blocks(&mut blocks, &self.known(&[]).await?);
        if !errors.is_empty() {
            return Err(Error::Invalid(errors));
        }
        let mut tx = self.db.begin().await?;
        config::update(&mut tx, CONFIG, original, &blocks).await?;
        invalidate(&mut tx, &[CACHE_TAG.to_owned()]).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Prepares the blocks for a page. A block that fails is left out.
    pub async fn build_blocks(
        &self,
        path: &str,
        viewer: Viewer<'_>,
    ) -> Result<(Vec<BuiltBlock>, CacheMetadata)> {
        let mut cache = CacheMetadata::default().with_tag(CACHE_TAG);
        let mut built = Vec::new();
        for block in self.blocks().await? {
            if !block.show.allows(path, viewer) {
                continue;
            }
            let Some(block_type) = self.block_types.get(&block.block_type) else {
                continue;
            };
            match block_type.build(self, &block.settings, viewer).await {
                Ok(content) => {
                    cache = cache.merge(content.cache);
                    built.extend(content.props.map(|props| BuiltBlock {
                        title: block.title,
                        region: block.region,
                        component: content.component,
                        props,
                        content_types: block.show.content_types,
                    }));
                }
                Err(error) => {
                    tracing::error!(?error, block_type = block.block_type, "a block failed");
                    // Without the block, the page should not be kept.
                    cache = cache.merge(CacheMetadata::uncacheable());
                }
            }
        }
        Ok((built, cache))
    }

    /// Whether the text of any block has the image.
    pub async fn uses_image(&self, image: EntityId) -> Result<bool> {
        Ok(self
            .blocks()
            .await?
            .iter()
            .any(|block| block.images().contains(&image)))
    }
}
