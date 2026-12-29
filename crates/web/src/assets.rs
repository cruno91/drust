use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

use serde::Deserialize;

use crate::{Error, Result};

const ENTRY: &str = "src/main.ts";

/// The built frontend files that every page loads.
#[derive(Debug, Default)]
pub struct Assets {
    pub(crate) script: String,
    pub(crate) styles: Vec<String>,
    /// The themes that the stylesheets define. Empty when it is not known.
    pub(crate) themes: BTreeSet<String>,
}

#[derive(Deserialize)]
struct Chunk {
    file: String,
    #[serde(default)]
    css: Vec<String>,
}

impl Assets {
    /// Reads the manifest written by `vite build`.
    pub fn load(dist: &Path) -> Result<Self> {
        let manifest = std::fs::read(dist.join(".vite/manifest.json")).map_err(Error::Frontend)?;
        let mut chunks: BTreeMap<String, Chunk> = serde_json::from_slice(&manifest)?;
        let entry = chunks
            .remove(ENTRY)
            .ok_or_else(|| Error::Frontend(std::io::Error::other("no entry in the manifest")))?;
        let themes = entry
            .css
            .iter()
            .filter_map(|file| std::fs::read_to_string(dist.join(file)).ok())
            .flat_map(|css| themes_in(&css))
            .collect();
        Ok(Self {
            script: entry.file,
            styles: entry.css,
            themes,
        })
    }

    /// Whether the frontend has this theme. Without stylesheets to look in,
    /// any theme is accepted.
    pub(crate) fn has_theme(&self, id: &str) -> bool {
        self.themes.is_empty() || self.themes.contains(id)
    }

    /// Changes with every build that changes the frontend.
    pub(crate) fn version(&self) -> &str {
        &self.script
    }
}

/// The IDs in selectors such as `:root[data-theme='fjord']`, with or without
/// the quotes that minifying removes.
fn themes_in(css: &str) -> BTreeSet<String> {
    css.split("data-theme=")
        .skip(1)
        .map(|rest| {
            rest.trim_start_matches(['\'', '"'])
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
                .collect::<String>()
        })
        .filter(|id| !id.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::themes_in;

    #[test]
    fn themes_are_found_in_a_stylesheet() {
        let css = ":root[data-theme='default']{--a:1}:root[data-theme=fjord]{--a:2}a[data-theme=\"x_y\"]{}";
        let found: Vec<_> = themes_in(css).into_iter().collect();
        assert_eq!(found, ["default", "fjord", "x_y"]);
    }
}
