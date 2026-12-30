//! Puts the Git commit into the version that `drust --version` prints and
//! upgrades record. `DRUST_COMMIT` wins, for builds without `.git`.

use std::{path::Path, process::Command};

fn main() {
    println!("cargo::rerun-if-env-changed=DRUST_COMMIT");
    let commit = std::env::var("DRUST_COMMIT")
        .ok()
        .map(|commit| commit.trim().to_owned())
        .filter(|commit| !commit.is_empty())
        .or_else(git_commit);
    let suffix = commit
        .map(|commit| format!(" ({commit})"))
        .unwrap_or_default();
    println!("cargo::rustc-env=DRUST_COMMIT_SUFFIX={suffix}");
}

fn git(args: &[&str]) -> Option<String> {
    let output = Command::new("git").args(args).output().ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8(output.stdout).ok()?.trim().to_owned())
}

/// The commit of drust's own repository, and nothing else: a checkout that
/// Cargo made can sit inside some other repository.
fn git_commit() -> Option<String> {
    let manifest = std::env::var("CARGO_MANIFEST_DIR").ok()?;
    let root = Path::new(&manifest).join("../..").canonicalize().ok()?;
    let top = Path::new(&git(&["rev-parse", "--show-toplevel"])?)
        .canonicalize()
        .ok()?;
    if top != root {
        return None;
    }
    for name in [
        "HEAD",
        &git(&["rev-parse", "--symbolic-full-name", "HEAD"])?,
    ] {
        if let Some(path) = git(&["rev-parse", "--git-path", name]) {
            println!("cargo::rerun-if-changed={path}");
        }
    }
    git(&["rev-parse", "--short=12", "HEAD"])
}
