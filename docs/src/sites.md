# Starting a site

A site is a repository of its own, with drust as a dependency. It holds only what is the site's:
its modules, its pages, its setup and how it is deployed. Updating drust is then a change to one
line, and never mixes drust's changes with the site's.

## Make one

Copy `template/` from drust's repository to a new repository, and follow its `README.md`. It has:

| Path | What it is |
|---|---|
| `Cargo.toml` | drust, as a Git dependency on a release tag, and the site's modules |
| `src/main.rs` | The site, described with `drust::Site` |
| `modules/hello/` | An example module with one page |
| `frontend/pages/` | The site's own Svelte pages |
| `config/` | The setup, exported with `drust export config` |
| `Dockerfile`, `deploy/` | The same production recipe as drust's own (see [Deploying](production.md)) |

`src/main.rs` is all a site needs:

```rust
fn main() -> anyhow::Result<()> {
    drust::Site::new()
        .module(hello::Hello)
        .pages(concat!(env!("CARGO_MANIFEST_DIR"), "/frontend/pages"))
        .run()
}
```

The program it makes has every command drust has (see
[Command line](getting-started.md#command-line)), with the site's modules.

## Pages

The frontend is drust's, with the site's pages added. `drust frontend FOLDER` puts it together:

- drust's frontend, from the drust that the program was built with,
- each module's `pages_dir` (see [Writing a module](modules.md#the-frontend)), in
  `src/modules/<module>/`,
- the site's pages, in `src/site/`.

Then npm builds it there:

```sh
cargo run -- frontend build/frontend
docker run --rm -v "$PWD/build/frontend:/app" -w /app node:24 sh -c 'npm ci && npm run build'
```

and `FRONTEND_DIST=build/frontend/dist` tells the server where it is. The folder is made again each
time, but npm's `node_modules` and `dist` are kept. `drust frontend` refuses a folder that has other
files in it.

A page is found in this order:

1. the site's pages: `Home.svelte` there **replaces** drust's `Home` page;
2. a module's pages, for names like `hello/Hello`;
3. drust's own pages.

> A page that replaces one of drust's gets the same props as drust's. They can change between
> releases, so check the pages you replaced each time you update drust.

`drust frontend` reads the folders that the crates were built from, so it only works where the
program was built. In Docker, that is the Rust stage, as the template's `Dockerfile` does.

## Updating drust

1. Read the "Upgrading" part of drust's `CHANGELOG.md` for every release since yours.
2. Change the tag in `Cargo.toml`, then `cargo update -p drust`.
3. Build. A module that no longer fits drust stops the build, before anything reaches the site.
4. Check your modules and the pages you replaced.
5. Back up, deploy, and run `drust upgrade` (see [Upgrading](backups.md#upgrading)).

Modules made by others are crates too, updated with `cargo update -p <name>`. They must depend on
the same drust as the site, with the same Git address and tag, or Cargo builds two copies that
can't be mixed.

Your site's `Cargo.lock` chooses the versions of drust's own dependencies, so they can be newer
than the ones drust was tested with. `cargo update -p drust` only changes drust.
