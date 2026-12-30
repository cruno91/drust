# Install and run

## What you need

- [Rust](https://rustup.rs)
- [Docker](https://docs.docker.com/get-docker/), which runs Postgres and builds the frontend (you
  don't need Node installed)

## First run

```sh
cp .env.example .env
docker compose up -d --wait                                        # starts Postgres
docker compose run --rm frontend sh -c "npm ci && npm run build"   # builds the frontend
cargo run -- setup admin                                           # creates an admin; asks for a password
cargo run                                                          # serves http://127.0.0.1:3000
```

Open <http://127.0.0.1:3000> and log in as `admin`.

The database is upgraded every time the program starts. See [Upgrading](backups.md#upgrading).

## Optional: server-side rendering

If you want search engines and slow connections to get finished HTML instead of a JavaScript app,
start the page renderer too:

```sh
docker compose up -d ssr
```

Then set `SSR_URL=http://127.0.0.1:13714` in `.env`. Restart `ssr` whenever you rebuild the
frontend.

## Where things are kept

Everything lives in the database, except uploads. Those go in the `media` folder by default, so back
it up along with the database. To keep uploads in S3 instead, see [File storage](file-storage.md).

## Command line

| Command | What it does |
|---|---|
| `drust` | Starts the site |
| `drust setup NAME` | Creates an administrator account (asks for a password) |
| `drust reset-two-factor NAME` | Removes someone's second login step so they can set it up again |
| `drust export FOLDER` | Writes the site's setup to files (see [Moving a site's setup](config-export.md)) |
| `drust import FOLDER [--dry-run \| --yes]` | Makes the site match the files |
| `drust upgrade [--dry-run] [--config FOLDER]` | Brings the database up to date after an update (see [Upgrading](backups.md#upgrading)) |
| `drust updates` | Lists what an upgrade would do |
| `drust cache-clear` | Empties every cache |
| `drust frontend FOLDER` | Gathers the frontend with the pages of a site and its modules (see [Starting a site](sites.md)) |
| `drust --version` | The version of drust, and the Git commit it was built from |

While developing, run these through Cargo, for example `cargo run -- export config/`.

This runs drust on its own. To build a site of your own on it, with its own modules and pages, see
[Starting a site](sites.md).
