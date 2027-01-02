# Changelog

What changed in each release of drust. [Releases](docs/src/releases.md) says how versions are
chosen. Sites read the **Upgrading** part of every release since theirs before they update.

## Unreleased

## 0.2.1 - 2027-01-01

### Added

- Dependency checks: cargo-deny (`deny.toml`) and npm audit run on every pull request, push to
  `main` and every day, and Dependabot proposes updates every week. See
  [Working on drust](docs/src/development.md#dependencies).
- Images on GHCR for each release (`ghcr.io/cruno91/drust` and `ghcr.io/cruno91/drust-renderer`),
  with signed build provenance and SBOM attestations, and a GitHub release with CycloneDX SBOMs of
  the images, the Rust crates and the npm packages. The images are scanned for known
  vulnerabilities on changes and every week. See [Releases](docs/src/releases.md#the-release-workflow).
- Security scanning in CI: CodeQL for the Rust code, the frontend and the workflows, gitleaks for
  secrets in git, and zizmor for the workflows, with the results in the repository's Security tab.
  `SECURITY.md` says how to report a vulnerability, and [Security](docs/src/security.md) describes
  how drust is built and checked.
- A scan of a running site with [OWASP ZAP](https://www.zaproxy.org) in CI
  (`.github/workflows/zap.yml`), on pull requests, pushes to main and weekly: `scripts/zap.sh`
  and the plan in `.zap/scan.yaml`. See [Testing](docs/src/testing.md).

### Changed

- The page renderer's image (the `renderer` stage of the `Dockerfile`) is now distroless Node.js,
  like the program's: it has no shell, npm, Yarn or package manager. It still runs as a user that
  is not root, on port 13714.

### Fixed

- Security advisories in dependencies: serde_json is now 1.0.158 (RUSTSEC-2026-0649, -0650 and
  -0659) and ammonia 4.2.9 (RUSTSEC-2026-0716 and RUSTSEC-2026-0756; drust's HTML cleaning
  allows no `math` or `set` elements and no `style` attributes, so it was not exposed).
- A site that was just set up no longer shows "Some updates have not run" on the status page. The
  server had an email module that `setup`, the server's start and `drust upgrade` did not know
  about, so the page waited for it to be installed and `drust upgrade` never did it.
- The status page has one "Database updates" line, which says whether an upgrade is waiting. The
  second line of that name, which showed the latest drust migration, is gone: `drust updates`
  and `drust --version` say the same.

### Upgrading

- Existing sites record the `mail` module on their next start or `drust upgrade`. Nothing else is
  needed.
- Pages that show a secret once (a webhook's secret, new two-factor recovery codes, and module
  pages that answer with `Reply::sensitive`) now appear on sites served over plain HTTP from an
  address other than `localhost`, where browsers cannot encrypt the history. There, they are kept
  out of the history instead. Production sites should still use HTTPS.
- Reloading a page with a new webhook secret or new recovery codes, or going back to one, now
  leads to the webhook's page or the two-factor page instead of a blank "405 Method Not Allowed".
- New recovery codes were kept in the browser's history as plain text. They are now kept out of
  it like a webhook's secret: encrypted over HTTPS, and not at all over plain HTTP.\

## 0.2.0 - 2026-12-30

### Added

- A new look for administration and the default theme, built on shadcn-svelte and Tailwind CSS:
  a sidebar of administration links in groups, a Light / Dark / System choice kept in a `mode`
  cookie, and components for module and site pages in `$lib/components/ui` and `$lib/ui`.
- Accessibility to WCAG 2.2 AA: a skip link, announced page changes, focus on the first field
  with an error, tested contrast in every theme, and axe in the browser test. See
  [Accessibility](docs/src/accessibility.md).
- `AdminLink::group` and `LinkGroup`, for where a module's links go in the sidebar.
- A QR code to scan when setting up two-factor login, drawn in the browser with
  [uqr](https://github.com/unjs/uqr) (MIT). The setup key and link stay next to it as its text
  alternative.

### Changed

- `ShownLink`, and the `adminLinks` of the page data, have a `group`.
- Every administration page, the login and account pages and the media library are rebuilt on the
  new components. Deleting asks in a dialog, lists can be reordered with Move up and Move down
  buttons, password fields have a Show password button, and the editor asks for a link's address
  in a dialog instead of the browser's prompt.

### Upgrading

- Themes use new variable names (see [Themes](docs/src/themes.md#the-variables)). In a theme of
  your own, rename `--text` to `--foreground`, `--surface` to `--background`, `--raised` to
  `--muted`, `--line` to `--border`, `--accent` to `--primary`, `--on-accent` to
  `--primary-foreground`, `--danger` to `--destructive`, `--muted` to `--muted-foreground`,
  `--heading-font` to `--font-heading` and `--column-width` to `--content-width`, and set the new
  ones you need. Every colour is now a `light-dark()` pair of hex colours, and must pass the
  contrast test.
- A theme's `Layout.svelte` needs `<main id="main" tabindex="-1">`, for the skip link and for
  focus after a page change.
- Module links without a group now appear under "Other". Give them one with `.group(...)`.
- The global classes such as `.card`, `.row` and `.muted` still work, but are deprecated: use the
  components instead. They will be removed in the next release.
- Sites made from `template/` depend on drust by tag. Change `tag = "v0.1.0"` to `tag = "v0.2.0"`
  in the site's `Cargo.toml`, then run `cargo update -p drust`.

## 0.1.0 - 2026-12-29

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
