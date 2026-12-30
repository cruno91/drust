# Changelog

What changed in each release of drust. [Releases](docs/src/releases.md) says how versions are
chosen. Sites read the **Upgrading** part of every release since theirs before they update.

## Unreleased

### Added

- `drust upgrade`, which brings the database up to date after an update: drust's migrations, the
  SQL and updates of modules, installing new modules, the setup import with `--config`, and
  emptying every cache. Also `drust updates`, `drust cache-clear`, and a "Database updates" line
  on the status page.
- Modules can have tables (`Module::schema`), updates that run once (`Module::updates`), code that
  runs when they are installed (`Module::install`), and their own Svelte pages
  (`Module::pages_dir`).
- Sites of their own: the `drust` crate, `drust::Site`, the `template/` folder, and
  `drust frontend`. A site's pages can replace drust's.
- `drust --version`.

### Changed

- The program is now built from the `drust` crate: `cargo build -p drust`, not `-p drust-web`.
- Only `serve`, `setup` and `upgrade` change the database schema. `export`, `import` and
  `reset-two-factor` refuse to run while an upgrade is pending.
- `import` and `upgrade --config` refuse a folder with no exported setup in it, instead of deleting
  the whole setup.

### Upgrading

- Migration `0031` adds the tables that keep track of upgrades. The first start records every
  module as installed.
- Scripts that ran `cargo build -p drust-web` or `cargo test -p drust-web --bin drust` now use
  `-p drust`.
- Set `AUTO_UPGRADE=off` if the server should refuse to start instead of upgrading the database.
