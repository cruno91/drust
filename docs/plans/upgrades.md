# Plan: upgrading a site, and its modules

Status: **phase 1 approved** by the owner on 2026-12-29, with the command named `drust upgrade`, `serve`
upgrading on start unless `AUTO_UPGRADE=off`, and a new `crates/upgrade`; built and merged. **Phase 2
approved** the same day: Git tags for now (not crates.io), and a site may replace built-in pages.

## Before this

- drust's SQL migrations ran every time the program connected, even for `export` or `setup`.
- There was no way to run Rust code once after an update. Data fixes had to be SQL, as in `0030_rename.sql`.
- Modules could not have tables, had no install step, and nothing recorded which modules a site had.
- Caches live in memory, so a restart empties them, but nothing could empty them while servers ran.
- `drust import DIR` already brings the setup in line with exported files.

## Phase 1: `drust upgrade`

### What a module can add (`crates/extend/src/upgrade.rs`)

| Drupal | drust |
|---|---|
| `hook_update_N`, schema | `Module::schema()`: SQL, numbered per module, kept with a SHA-256 checksum |
| `hook_post_update_NAME` | `Module::updates()` with `Stage::AfterSchema`: Rust code that runs once |
| `hook_deploy_NAME` | `Module::updates()` with `Stage::AfterConfig`: runs after the setup is imported |
| `hook_install` | `Module::install()`: runs once, and the module's updates are recorded as done without running |

```rust
pub struct Migration { pub id: &'static str, pub sql: &'static str }   // id: "0001_forecasts"
pub enum Stage { AfterSchema, AfterConfig }
pub struct Update { pub id: &'static str, pub description: &'static str, pub stage: Stage, pub run: Arc<dyn UpdateFn> }
#[async_trait] pub trait UpdateFn: Send + Sync { async fn run(&self, ctx: UpdateContext) -> Result<(), UpdateError>; }
// with a blanket impl for `async fn(UpdateContext) -> Result<(), UpdateError>`
pub struct UpdateContext { pub db: PgPool, pub modules: Modules }   // + enqueue(kind, payload)
pub enum UpdateError { Database, Entity, System, Failed(String) }  // thiserror

trait Module {
    fn schema(&self) -> Vec<Migration> { vec![] }
    fn updates(&self) -> Vec<Update> { vec![] }
    fn install(&self) -> Option<Arc<dyn UpdateFn>> { None }
}
```

- IDs are lower case letters, digits and `_`, unique within the module, and run in sorted order.
- Updates are not batched: there is no request timeout to dodge. Large work, such as reindexing, goes on the
  job queue with `ctx.enqueue`, so the site serves again while it runs.
- A module's tables start with its ID (`weather_forecasts`). This is a documented rule; SQL is not parsed.

### Tables (`0031_upgrades.sql`)

```sql
installed_modules (id text PK, installed_at timestamptz)
applied_updates   (module text, kind text CHECK (kind IN ('schema', 'update')), id text,
                   checksum bytea, applied_at timestamptz, duration_ms integer,
                   PRIMARY KEY (module, kind, id))
upgrades          (id bigint identity PK, started_at, finished_at, drust_version text,
                   outcome text CHECK (outcome IN ('running', 'done', 'failed')), steps jsonb)
```

drust's own migrations stay in sqlx's `_sqlx_migrations`, so sites need no conversion. Rust updates of drust
itself belong to its built-in modules (`entity`, `system`, ...).

### Which modules are new

- **A new site** (no drust migrations applied yet): every module is installed.
- **A site from before this plan** (migrations applied, but no `installed_modules` table): every module is
  recorded as installed without `install()`, because it was already running. Its schema and updates run.
- **Otherwise:** a module with no row is installed. A row with no module in the program stops the upgrade;
  `drust upgrade --forget ID` removes the row and the module's applied updates, and leaves its tables.

### The steps

`crates/upgrade` sits above `extend` and below the program. It does not depend on `transfer`: the setup
import is passed in as a `ConfigStage` trait object, which `main.rs` implements with the existing import.

1. Take the advisory lock `drust upgrade`, on its own connection, held to the end.
2. **Plan**, and refuse to start when:
   - a module's applied SQL has a different checksum from the program's;
   - the database has drust migrations, module SQL or updates that the program does not have, which means
     older code is running against a newer database ("restore the backup from before the upgrade");
   - an installed module is missing from the program;
   - two migrations or updates of a module have the same ID, or an ID is not valid.

   `--dry-run` prints the plan and stops. The setup is compared only when no schema change is pending;
   otherwise the plan says it will be compared after the database is updated.
3. drust's own migrations (`drust_db::MIGRATOR`).
4. Module SQL, in module order, each file in a transaction with its `applied_updates` row. New modules get
   all of theirs, then `install()`, then their updates are recorded as done.
5. `AfterSchema` updates, in module order. Each is recorded when it succeeds.
6. With `--config DIR` (or `CONFIG_DIR`): the setup import. Problems stop the upgrade.
7. `AfterConfig` updates.
8. Empty every cache: `drust_cache::invalidate_all`, which invalidates the tag `*` that every entry now has.
9. Mark the `upgrades` row `done` (or `failed`, with the step) and write an audit line.

Nothing is undone when a step fails, as in Drupal. Running `upgrade` again carries on.

### The program

- `drust_db::connect` only connects. `drust_db::migrate` applies drust's own migrations.
- `drust upgrade [--dry-run] [--config DIR] [--forget ID]` does the steps above.
- `drust updates` prints what is pending (`drush updatedb:status`).
- `drust cache-clear` does step 8.
- `serve` does steps 1-5 and 8 on start, unless `AUTO_UPGRADE=off`, in which case it refuses to start while
  anything is pending. It never imports the setup, because importing deletes.
- `setup NAME` does the same as `serve` first, since it is how a new site starts.
- `export`, `import` and `reset-two-factor` refuse to run while anything is pending.
- The log writer starts after the upgrade, so that the log table exists; entries wait in its queue.
- A status check, "Database updates", is an error while anything is pending.

### Tests

- Unit: ordering, ID validation, the three cases of new modules.
- `crates/upgrade/tests`: install, running again does nothing, a changed checksum and an unknown update stop
  it, a missing module stops it and `--forget` clears it, a failing update is retried by the next run, the
  setup stage runs between the two kinds of update, and `invalidate_all` empties caches.
- `crates/cache/tests`: `invalidate_all`.

## Phase 2: how sites get new versions

### Versions

- Tags in semver (`v0.2.0`). The workspace version follows them. Only Git tags for now: crates.io would
  only package what is inside each crate.
- `CHANGELOG.md`, with an "Upgrading" part per release: new migrations and updates, and anything a person
  has to do. `docs/src/releases.md` says how to make a release.
- `drust --version` prints the version and the Git commit, from a build script (`DRUST_COMMIT` wins, for
  builds without `.git`). The `upgrades` table records the same text in `drust_version`, so no migration.

### The program moves into a crate called `drust`

- `crates/drust` (package `drust`) holds what `crates/web/src/main.rs` had, as a library:
  `drust::Site::new().module(m).pages(dir).run()`. Its own `main.rs` is that, with no modules, for
  developing drust. `crates/web` has no binary any more. A binary in `web` cannot call `drust`,
  because `drust` depends on `web`.
- `drust` re-exports the crates a module needs (`drust::extend`, `drust::auth`, `drust::core`, ...), so a
  site or a module depends on `drust` alone, and always on the same version as the program.

### A site is its own repository

`template/` in this repository, outside the workspace, is copied to start a site:

```
my-site/
  Cargo.toml          # drust = { git = "...", tag = "v0.2.0" }; a workspace with modules/*
  src/main.rs         # drust::Site::new().module(Arc::new(hello::Hello)).pages(...).run()
  modules/hello/      # an example module with a page
  frontend/pages/     # the site's own Svelte pages, which may replace drust's
  config/             # exported setup, committed; CONFIG_DIR points here
  deploy/             # compose file, Caddyfile, .env.example
  Dockerfile
```

- Updating drust: change the tag, `cargo update -p drust`, build, `drust upgrade --config config`.
- Modules made by others are crates from Git, updated with `cargo update -p <name>`. A module that does not
  fit the new drust stops the build, not the running site.

### The frontend

- `Module::pages_dir()` returns the folder of a module's Svelte files, written as
  `concat!(env!("CARGO_MANIFEST_DIR"), "/pages")`, so the program knows where it was built from. drust's
  own frontend is found the same way, from the `drust` crate. No `cargo metadata` is needed.
- `drust frontend OUT` copies drust's frontend (without `node_modules` and `dist`) to `OUT`, each module's
  folder to `OUT/src/modules/<module>/`, and the site's pages to `OUT/src/site/`. It needs no database.
  The site then builds `OUT` with npm, as drust does now. It only works where the program was built, which
  is the Rust stage of the Dockerfile.
- `app.ts` looks a page up in `site/` first, then `modules/<module>/` for names with a `/`
  (`hello/Hello`), then drust's `pages/`. So a site page called `Home.svelte` replaces drust's.
- `$lib` points to drust's `src/lib`, so module and site pages can use its components.
- Modules cannot add npm packages: the frontend has drust's `package-lock.json`.

### Checks

- Unit tests: copying the frontend (what is left out, where modules and site pages go, bad module IDs).
- The template is built in a scratch copy against this checkout, its frontend is gathered and built, and
  the example module's page is in the bundle.
