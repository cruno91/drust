# A drust site

This is a site built on [drust](https://github.com/cruno91/drust). drust itself is a dependency,
so this repository holds only what is the site's own:

| Path | What it is |
|---|---|
| `Cargo.toml` | The version of drust (a Git tag), and the site's modules |
| `src/main.rs` | The site: drust, its modules, and its pages |
| `modules/` | The site's own modules, one crate each. `hello` is an example |
| `frontend/pages/` | The site's Svelte pages. One with the name of a page of drust's replaces it |
| `config/` | The site's setup, exported with `drust export config` |
| `deploy/`, `Dockerfile` | Running it on a server |

## Start

Copy this folder to a new repository. Change `name` in `Cargo.toml`. Then, with a Postgres database
and Docker for the frontend:

```sh
cp .env.example .env                     # then set DATABASE_URL
cargo run -- frontend build/frontend     # gathers drust's frontend, and the modules' and site's pages
docker run --rm -v "$PWD/build/frontend:/app" -w /app node:24 sh -c 'npm ci && npm run build'
cargo run -- setup admin                 # asks for a password
cargo run                                # serves http://127.0.0.1:3000
```

Commit `Cargo.lock`: the Docker build uses exactly what it says.

Run the two frontend lines again after changing a page. `build/` is made again each time, but npm's
packages are kept.

## Pages

- A module's pages are in the folder its `pages_dir` names. `Reply::page("hello/Hello", ...)` shows
  `modules/hello/pages/Hello.svelte`.
- The site's pages are in `frontend/pages/`. `Home.svelte` there replaces drust's own `Home`
  page, and a new name is a new page.
- Pages can use drust's components through `$lib`, as in `import Title from '$lib/Title.svelte'`.
- Modules and pages can't add npm packages: the frontend uses drust's `package-lock.json`.

A page that replaces one of drust's gets the same props. Check them when you update drust.

## Modules made by others

A module is a crate. Add it to `Cargo.toml`, from Git, with the same `drust` as the site's:

```toml
weather = { git = "https://example.com/weather.git", tag = "v1.2.0" }
```

and add it to `src/main.rs` with `.module(weather::Weather)`. Update it with
`cargo update -p weather`.

## Updating drust

1. Read the "Upgrading" part of drust's `CHANGELOG.md` for every release since yours.
2. Change the tag in `Cargo.toml`, then run `cargo update -p drust`.
3. Build, and check that your modules and pages still work.
4. Back up the database, deploy, and run `drust upgrade`:

```sh
alias site='docker compose -f deploy/compose.yaml --env-file deploy/.env'
site up -d --build                                  # upgrades the database on start
site run --rm drust upgrade --config /config        # also imports config/ (check --dry-run first)
```

If a module doesn't fit the new drust, the build fails, so the running site is never left half-updated.

## Deploying

```sh
cp deploy/.env.example deploy/.env    # then edit it: domain, passwords, SECRET_KEY, email
site up -d --build
site run --rm drust setup admin
```

drust's docs cover the settings, backups and upgrades.

If drust's repository is private, the build needs access to it. Use `cargo` with
`CARGO_NET_GIT_FETCH_WITH_CLI=true` and your Git credentials locally, and a
[build secret](https://docs.docker.com/build/building/secrets/) and Git in the build stage of the Dockerfile.
