# Working on Rustpal

Set up a development site first ([Install and run](getting-started.md)).

## Everyday commands

| Task | Command |
|---|---|
| Run every check before a commit | `scripts/check.sh` |
| Open every page in a browser, with each theme | `scripts/e2e.sh` (screenshots in `e2e/screenshots/`) |
| Test | `cargo test --workspace` |
| Lint | `cargo clippy --workspace --all-targets -- -D warnings` |
| Format | `cargo fmt --all` |
| Check the frontend | `docker compose run --rm frontend npm run check` |
| Rebuild the frontend as you edit | `docker compose run --rm frontend npx vite build --watch` |

## SQL queries

SQL queries are checked against the database at compile time, using
[sqlx](https://github.com/launchbadge/sqlx). The saved query data in `.sqlx/` lets the project build
without a database.

After you change a query, install `sqlx-cli` and update the saved data:

```sh
sqlx migrate run --source crates/db/migrations
cargo sqlx prepare --workspace -- --all-targets
```

Commit the changes in `.sqlx/`, new files included.

## Continuous integration

`.github/workflows/check.yml` runs on every pull request and every push to `main`:

1. `scripts/check.sh` against a Postgres service: formatting, migrations, clippy, tests, saved query
   data and the frontend.
2. The browser test, `scripts/e2e.sh`.

It fails if a commit leaves `.sqlx` or formatting out of date. Screenshots from a failed browser
test are kept as an artifact of the run. The workflow needs no secrets. The first run is slow
because nothing is cached yet.

## Documentation

These docs are an [mdBook](https://rust-lang.github.io/mdBook/) in `docs/`. To preview them as you
edit:

```sh
cargo install mdbook --version 0.5.4
mdbook serve docs --open
```

`.github/workflows/docs.yml` publishes them to GitHub Pages on every push to `main` that changes
`docs/`.
