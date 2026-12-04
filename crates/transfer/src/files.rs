use std::{fs, path::Path};

use crate::{Error, Items, Result, snapshot::is_known};

/// Writes one file per item, and removes the files of items that are gone.
pub fn write_folder(folder: &Path, items: &Items) -> Result<()> {
    fs::create_dir_all(folder).map_err(|error| Error::File(folder.into(), error))?;
    for (name, path) in list(folder)? {
        // Other files in the folder are not ours to remove.
        if is_known(&name) && !items.contains_key(&name) {
            fs::remove_file(&path).map_err(|error| Error::File(path, error))?;
        }
    }
    for (name, item) in items {
        let path = folder.join(format!("{name}.json"));
        let json = format!("{item:#}\n");
        fs::write(&path, json).map_err(|error| Error::File(path, error))?;
    }
    Ok(())
}

pub fn read_folder(folder: &Path) -> Result<Items> {
    let mut items = Items::new();
    for (name, path) in list(folder)? {
        let json = fs::read(&path).map_err(|error| Error::File(path.clone(), error))?;
        let item = serde_json::from_slice(&json).map_err(|error| Error::Json(path, error))?;
        items.insert(name, item);
    }
    Ok(items)
}

/// The JSON files in the folder, by item name.
fn list(folder: &Path) -> Result<Vec<(String, std::path::PathBuf)>> {
    let in_folder = |error| Error::File(folder.into(), error);
    let mut files = Vec::new();
    for entry in fs::read_dir(folder).map_err(in_folder)? {
        let path = entry.map_err(in_folder)?.path();
        let name = path.file_name().and_then(|name| name.to_str());
        if let Some(name) = name.and_then(|name| name.strip_suffix(".json")) {
            files.push((name.to_owned(), path));
        }
    }
    Ok(files)
}
