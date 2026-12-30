# Releases

drust is released as Git tags: sites depend on a tag, as [Starting a site](sites.md) says. It is not
published on crates.io.

## Versions

Versions follow [semantic versioning](https://semver.org). Before 1.0, a change that sites must
adapt to raises the middle number (0.2.0 to 0.3.0), and anything else the last (0.2.0 to 0.2.1).
These count as changes sites must adapt to:

- a change to a public Rust API that a module could use, such as the `Module` trait;
- a change to the props of a page, which breaks sites that replaced the page;
- a setting that is removed or now means something else;
- anything someone has to do by hand to upgrade.

New migrations and updates are not breaking on their own: `drust upgrade` applies them.

## Making a release

1. Make sure `scripts/check.sh` and `scripts/e2e.sh` pass on `main`.
2. Set `version` under `[workspace.package]` in `Cargo.toml`, and run `cargo check` so that
   `Cargo.lock` follows.
3. In `CHANGELOG.md`, turn "Unreleased" into the version and the date, and start a new
   "Unreleased" above it.
4. Commit, then tag and push the tag:

   ```sh
   git tag -a v0.2.0 -m "drust 0.2.0"
   git push origin v0.2.0
   ```

A tag never moves once it is pushed: sites have it in their `Cargo.lock`. Fix a mistake with the
next version.

## The changelog

Each release has the parts that apply:

- **Added**, **Changed**, **Fixed**, **Removed**: what a site owner notices.
- **Upgrading**: what to do, in order. Include new migrations and updates and anything they take
  long on, settings that changed, the props of pages that changed, and `Module` methods that
  changed.
