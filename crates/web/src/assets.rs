use std::{collections::BTreeMap, path::Path};

use serde::Deserialize;

use crate::{Error, Result};

const ENTRY: &str = "src/main.ts";

/// The built frontend files that every page loads.
#[derive(Debug, Default)]
pub struct Assets {
    pub(crate) script: String,
    pub(crate) styles: Vec<String>,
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
        Ok(Self {
            script: entry.file,
            styles: entry.css,
        })
    }

    /// Changes with every build that changes the frontend.
    pub(crate) fn version(&self) -> &str {
        &self.script
    }
}
