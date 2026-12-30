//! `drust frontend FOLDER`: puts drust's frontend, the pages of the site's
//! modules and the site's own pages together in one folder, which npm then
//! builds.
//!
//! Every path is the one the crates were built from, so this only works where
//! the program was built, such as the Rust stage of a Dockerfile.

use std::{
    collections::BTreeSet,
    fs, io,
    path::{Path, PathBuf},
};

use anyhow::{Context, bail};
use drust_extend::is_valid_update_id;

use crate::Site;

/// drust's own frontend, where this crate was built.
const SOURCE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../frontend");
/// Marks a folder this command made, which it may empty again.
const MARKER: &str = ".drust-frontend";
/// What npm makes. Kept when the folder is made again, so that the next build
/// does not start from nothing.
const NPM: [&str; 2] = ["node_modules", "dist"];

pub(crate) fn gather(site: &Site, out: &Path) -> anyhow::Result<()> {
    let modules: Vec<(String, PathBuf)> = site
        .modules
        .iter()
        .filter_map(|module| {
            module
                .pages_dir()
                .map(|dir| (module.id().to_owned(), PathBuf::from(dir)))
        })
        .collect();
    gather_from(Path::new(SOURCE), &modules, site.pages.as_deref(), out)
}

fn gather_from(
    source: &Path,
    modules: &[(String, PathBuf)],
    site_pages: Option<&Path>,
    out: &Path,
) -> anyhow::Result<()> {
    if !source.join("package.json").is_file() {
        bail!(
            "drust's frontend is not at {}: run this where the program was built",
            source.display()
        );
    }
    let mut seen = BTreeSet::new();
    for (id, dir) in modules {
        if !is_valid_update_id(id) {
            bail!("the module ID `{id}` must be lower case letters, digits and underscores");
        }
        if !seen.insert(id) {
            bail!("two modules are called `{id}`");
        }
        if !dir.is_dir() {
            bail!(
                "the pages of the module `{id}` are not at {}: run this where the program was built",
                dir.display()
            );
        }
    }
    if let Some(dir) = site_pages
        && !dir.is_dir()
    {
        bail!("the site's pages are not at {}", dir.display());
    }

    empty(out)?;
    copy_dir(source, out, &NPM).context("could not copy drust's frontend")?;
    for (id, dir) in modules {
        copy_dir(dir, &out.join("src/modules").join(id), &[])
            .with_context(|| format!("could not copy the pages of the module `{id}`"))?;
    }
    if let Some(dir) = site_pages {
        copy_dir(dir, &out.join("src/site"), &[]).context("could not copy the site's pages")?;
    }
    fs::write(
        out.join(MARKER),
        "Made by `drust frontend`, which empties it again.\n",
    )?;
    Ok(())
}

/// Makes `out` an empty folder, but for what npm made. Refuses a folder with
/// something in it that this command did not make.
fn empty(out: &Path) -> anyhow::Result<()> {
    if !out.exists() {
        fs::create_dir_all(out)?;
        return Ok(());
    }
    let mut entries = fs::read_dir(out)?.peekable();
    if entries.peek().is_some() && !out.join(MARKER).is_file() {
        bail!(
            "{} has files that `drust frontend` did not put there; give it an empty or new folder",
            out.display()
        );
    }
    for entry in entries {
        let entry = entry?;
        if NPM.iter().any(|kept| entry.file_name() == *kept) {
            continue;
        }
        if entry.file_type()?.is_dir() {
            fs::remove_dir_all(entry.path())?;
        } else {
            fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}

/// Copies files and folders, leaving out the names in `skip` at the top, and
/// anything that is neither, such as links.
fn copy_dir(from: &Path, to: &Path, skip: &[&str]) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let name = entry.file_name();
        if skip.iter().any(|skipped| name == *skipped) {
            continue;
        }
        let kind = entry.file_type()?;
        if kind.is_dir() {
            copy_dir(&entry.path(), &to.join(&name), &[])?;
        } else if kind.is_file() {
            fs::copy(entry.path(), to.join(&name))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    /// A frontend like drust's, a module with a page, and a site page.
    fn sources(root: &Path) -> (PathBuf, Vec<(String, PathBuf)>, PathBuf) {
        let source = root.join("frontend");
        write(&source.join("package.json"), "{}");
        write(&source.join("src/pages/Front.svelte"), "drust's front");
        write(&source.join("node_modules/x/index.js"), "");
        write(&source.join("dist/app.js"), "");
        let module = root.join("weather/pages");
        write(&module.join("Forecast.svelte"), "forecast");
        write(&module.join("parts/Day.svelte"), "day");
        let site = root.join("site/pages");
        write(&site.join("Front.svelte"), "the site's front");
        (source, vec![("weather".into(), module)], site)
    }

    #[test]
    fn everything_is_put_together_without_what_npm_made() {
        let root = tempfile::tempdir().unwrap();
        let (source, modules, site) = sources(root.path());
        let out = root.path().join("out");
        gather_from(&source, &modules, Some(&site), &out).unwrap();

        let read = |path: &str| fs::read_to_string(out.join(path)).unwrap();
        assert_eq!(read("src/pages/Front.svelte"), "drust's front");
        assert_eq!(read("src/modules/weather/Forecast.svelte"), "forecast");
        assert_eq!(read("src/modules/weather/parts/Day.svelte"), "day");
        assert_eq!(read("src/site/Front.svelte"), "the site's front");
        assert!(!out.join("node_modules").exists());
        assert!(!out.join("dist").exists());
    }

    #[test]
    fn making_it_again_keeps_what_npm_made_and_drops_old_pages() {
        let root = tempfile::tempdir().unwrap();
        let (source, modules, site) = sources(root.path());
        let out = root.path().join("out");
        gather_from(&source, &modules, Some(&site), &out).unwrap();
        write(&out.join("node_modules/installed.js"), "");
        write(&out.join("src/site/Old.svelte"), "");

        gather_from(&source, &modules, None, &out).unwrap();
        assert!(out.join("node_modules/installed.js").exists());
        assert!(!out.join("src/site").exists());
    }

    #[test]
    fn a_folder_with_other_files_is_refused() {
        let root = tempfile::tempdir().unwrap();
        let (source, modules, _) = sources(root.path());
        let out = root.path().join("out");
        write(&out.join("notes.txt"), "mine");
        let error = gather_from(&source, &modules, None, &out).unwrap_err();
        assert!(error.to_string().contains("did not put there"), "{error}");
        assert!(out.join("notes.txt").exists());
    }

    #[test]
    fn missing_folders_and_bad_module_ids_are_refused() {
        let root = tempfile::tempdir().unwrap();
        let (source, modules, site) = sources(root.path());
        let out = root.path().join("out");
        let gather = |source: &Path, modules: &[(String, PathBuf)], site: Option<&Path>| {
            gather_from(source, modules, site, &out)
                .unwrap_err()
                .to_string()
        };

        assert!(gather(&root.path().join("nowhere"), &modules, None).contains("drust's frontend"));
        let missing = vec![("weather".to_owned(), root.path().join("gone"))];
        assert!(gather(&source, &missing, None).contains("the module `weather`"));
        assert!(gather(&source, &[], Some(&root.path().join("gone"))).contains("site's pages"));
        for id in ["../escape", "Weather", ""] {
            let bad = vec![(id.to_owned(), site.clone())];
            assert!(
                gather(&source, &bad, None).contains("must be lower case"),
                "{id}"
            );
        }
        let twice = [modules.clone(), modules].concat();
        assert!(gather(&source, &twice, None).contains("two modules"));
        assert!(!out.exists(), "nothing is made when something is wrong");
    }

    #[test]
    fn drusts_frontend_is_where_the_crate_was_built() {
        assert!(Path::new(SOURCE).join("package.json").is_file());
    }
}
