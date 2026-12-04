use std::collections::BTreeMap;

use rustpal_cache::invalidate;
use rustpal_entity::{Error, Result, config};
use serde::{Deserialize, Serialize};

use crate::{Layout, LinkTarget};

const CONFIG: &str = "site";

/// Settings for the whole site.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Site {
    pub name: String,
    /// Content or a view to show on the front page, instead of what is newest.
    pub front_page: Option<LinkTarget>,
}

impl Site {
    /// The tag to invalidate when the settings change.
    pub const CACHE_TAG: &str = "site";
}

impl Layout {
    pub async fn site(&self) -> Result<Site> {
        config::get(&self.db, CONFIG).await?.ok_or(Error::NotFound)
    }

    /// Changes the settings. `original` is the version that was edited.
    pub async fn save_site(&self, original: &Site, site: &Site) -> Result<()> {
        let mut errors = BTreeMap::new();
        if site.name.trim().is_empty() {
            errors.insert("name".into(), "Enter a name.".into());
        }
        if let Some(target) = &site.front_page {
            let error = match target {
                LinkTarget::Node(_) | LinkTarget::View(_) => {
                    self.load_targets(&[target]).await?.error(target)
                }
                LinkTarget::Term(_) | LinkTarget::Url(_) => Some("Choose content or a view."),
            };
            if let Some(error) = error {
                errors.insert("front_page".into(), error.into());
            }
        }
        if !errors.is_empty() {
            return Err(Error::Invalid(errors));
        }
        let mut tx = self.db.begin().await?;
        config::update(&mut tx, CONFIG, original, site).await?;
        invalidate(&mut tx, &[Site::CACHE_TAG.to_owned()]).await?;
        tx.commit().await?;
        Ok(())
    }
}
