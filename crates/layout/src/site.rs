use std::collections::BTreeMap;

use rustpal_cache::invalidate;
use rustpal_entity::{Error, Result, SearchLanguage, config, enqueue_reindex};
use serde::{Deserialize, Serialize};

use crate::{Known, Layout, LinkTarget};

const CONFIG: &str = "site";

/// Settings for the whole site.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Site {
    pub name: String,
    /// Content or a view to show on the front page, instead of what is newest.
    pub front_page: Option<LinkTarget>,
    /// Look of public pages. The ID of a folder in `frontend/src/themes`.
    #[serde(default = "default_theme")]
    pub theme: String,
    /// Look of administration pages.
    #[serde(default = "default_theme")]
    pub admin_theme: String,
    /// How search cuts up and shortens words. Sites from before search have
    /// no shortening.
    #[serde(default)]
    pub search_language: SearchLanguage,
}

/// Sites from before there were themes keep looking as they did.
fn default_theme() -> String {
    "default".to_owned()
}

/// Theme IDs end up in the page's HTML, so they are limited to what folder
/// names in the frontend use.
fn is_theme_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 40
        && id
            .chars()
            .all(|char| char.is_ascii_lowercase() || char.is_ascii_digit() || char == '-')
}

impl Site {
    /// The themes among `themes` that the frontend does not have, by form
    /// field. Nothing is wrong when `themes` is empty, as then it is not known.
    pub fn unknown_themes(&self, themes: &[String]) -> BTreeMap<String, String> {
        let mut errors = BTreeMap::new();
        if themes.is_empty() {
            return errors;
        }
        for (field, theme) in [("theme", &self.theme), ("admin_theme", &self.admin_theme)] {
            if !themes.contains(theme) {
                errors.insert(field.into(), "Choose a theme.".into());
            }
        }
        errors
    }

    /// The tag to invalidate when the settings change.
    pub const CACHE_TAG: &str = "site";

    /// What is wrong with the settings, by form field.
    pub fn errors(&self, known: &Known) -> BTreeMap<String, String> {
        let mut errors = BTreeMap::new();
        if self.name.trim().is_empty() {
            errors.insert("name".into(), "Enter a name.".into());
        }
        for (field, theme) in [("theme", &self.theme), ("admin_theme", &self.admin_theme)] {
            if !is_theme_id(theme) {
                errors.insert(field.into(), "Choose a theme.".into());
            }
        }
        let error = self.front_page.as_ref().and_then(|target| match target {
            LinkTarget::Node(_) | LinkTarget::View(_) => target.error(known),
            LinkTarget::Term(_) | LinkTarget::Url(_) => Some("Choose content or a view."),
        });
        if let Some(error) = error {
            errors.insert("front_page".into(), error.into());
        }
        errors
    }
}

impl Layout {
    pub async fn site(&self) -> Result<Site> {
        config::get(&self.db, CONFIG).await?.ok_or(Error::NotFound)
    }

    /// Changes the settings. `original` is the version that was edited.
    pub async fn save_site(&self, original: &Site, site: &Site) -> Result<()> {
        let links: Vec<_> = site.front_page.iter().collect();
        let mut errors = site.errors(&self.known(&links).await?);
        errors.extend(site.unknown_themes(&self.themes));
        if !errors.is_empty() {
            return Err(Error::Invalid(errors));
        }
        let mut tx = self.db.begin().await?;
        config::update(&mut tx, CONFIG, original, site).await?;
        if original.search_language != site.search_language {
            enqueue_reindex(&mut tx).await?;
        }
        invalidate(&mut tx, &[Site::CACHE_TAG.to_owned()]).await?;
        tx.commit().await?;
        Ok(())
    }
}
