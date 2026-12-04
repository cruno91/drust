use std::collections::BTreeMap;

use rustpal_cache::invalidate;
use rustpal_core::CacheMetadata;
use rustpal_entity::{Error, Result, config, id_error};
use serde::{Deserialize, Serialize};

use crate::{Known, Layout, Link, LinkTarget, Viewer};

const PREFIX: &str = "menu.";

/// A list of links. Each can have links below it, but those cannot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Menu {
    pub id: String,
    pub label: String,
    pub links: Vec<MenuLink>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MenuLink {
    pub label: String,
    pub target: LinkTarget,
    #[serde(default)]
    pub children: Vec<MenuLink>,
}

impl Menu {
    /// Where all the links lead.
    pub fn targets(&self) -> Vec<&LinkTarget> {
        let links = self
            .links
            .iter()
            .flat_map(|link| [link].into_iter().chain(&link.children));
        links.map(|link| &link.target).collect()
    }

    /// What is wrong with the menu, by form field.
    pub fn errors(&self, known: &Known) -> BTreeMap<String, String> {
        let mut errors = BTreeMap::new();
        if let Some(error) = id_error(&self.id) {
            errors.insert("id".into(), error.into());
        }
        if self.label.trim().is_empty() {
            errors.insert("label".into(), "Enter a name.".into());
        }
        let mut check = |link: &MenuLink, path: &str| {
            if link.label.trim().is_empty() {
                errors.insert(format!("{path}.label"), "Enter a label.".into());
            }
            if let Some(error) = link.target.error(known) {
                errors.insert(format!("{path}.target"), error.into());
            }
        };
        for (index, link) in self.links.iter().enumerate() {
            let path = format!("links.{index}");
            check(link, &path);
            for (index, child) in link.children.iter().enumerate() {
                check(child, &format!("{path}.children.{index}"));
            }
        }
        if self
            .links
            .iter()
            .flat_map(|link| &link.children)
            .any(|link| !link.children.is_empty())
        {
            errors.insert("form".into(), "Menus can only have two levels.".into());
        }
        errors
    }
}

impl Layout {
    pub async fn menus(&self) -> Result<Vec<Menu>> {
        config::list(&self.db, PREFIX).await
    }

    pub async fn menu(&self, id: &str) -> Result<Menu> {
        config::get(&self.db, &format!("{PREFIX}{id}"))
            .await?
            .ok_or(Error::NotFound)
    }

    /// Creates a menu, or changes `original`: the version that was edited.
    pub async fn save_menu(&self, original: Option<&Menu>, menu: &Menu) -> Result<()> {
        let mut errors = menu.errors(&self.known(&menu.targets()).await?);
        if original.is_some_and(|original| original.id != menu.id) {
            errors.insert("id".into(), "The ID cannot be changed.".into());
        }
        if !errors.is_empty() {
            return Err(Error::Invalid(errors));
        }
        let name = format!("{PREFIX}{}", menu.id);
        let mut tx = self.db.begin().await?;
        match original {
            Some(original) => config::update(&mut tx, &name, original, menu).await?,
            None => config::create(&mut tx, &name, menu).await?,
        }
        invalidate(&mut tx, &[cache_tag(&menu.id)]).await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn delete_menu(&self, id: &str) -> Result<()> {
        let mut tx = self.db.begin().await?;
        config::delete(&mut tx, &format!("{PREFIX}{id}")).await?;
        invalidate(&mut tx, &[cache_tag(id)]).await?;
        tx.commit().await?;
        Ok(())
    }

    /// The links that the viewer can follow. Links below one that they cannot
    /// follow are left out too.
    pub async fn menu_links(
        &self,
        id: &str,
        viewer: Viewer<'_>,
    ) -> Result<(Vec<Link>, CacheMetadata)> {
        let mut cache = CacheMetadata::default().with_tag(cache_tag(id));
        let menu = match self.menu(id).await {
            Ok(menu) => menu,
            Err(Error::NotFound) => return Ok((vec![], cache)),
            Err(error) => return Err(error),
        };
        let targets = self.load_targets(&menu.targets()).await?;
        let mut resolve = |link: &MenuLink| {
            let (url, depends_on) = targets.resolve(&link.target, viewer);
            cache = std::mem::take(&mut cache).merge(depends_on);
            url.map(|url| Link {
                label: link.label.clone(),
                url,
                children: vec![],
            })
        };
        let mut links = Vec::new();
        for link in &menu.links {
            if let Some(mut shown) = resolve(link) {
                shown.children = link.children.iter().filter_map(&mut resolve).collect();
                links.push(shown);
            }
        }
        Ok((links, cache))
    }
}

fn cache_tag(id: &str) -> String {
    format!("menu:{id}")
}
