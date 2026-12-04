# Rustpal

A content management system in Rust, inspired by Drupal, with a Svelte frontend.

## Run it

You need Rust and Docker.

```sh
cp .env.example .env
docker compose up -d --wait
docker compose run --rm frontend sh -c "npm ci && npm run build"
cargo run -- setup admin   # asks for a password
cargo run                  # http://127.0.0.1:3000
```

To send search engines and slow connections finished HTML, also run `docker compose up -d ssr` and
set `SSR_URL` in `.env`. Restart `ssr` after rebuilding the frontend.

Uploads are kept in the `media` folder. Back it up together with the database.

## Work on it

| Task | Command |
|---|---|
| Test | `cargo test --workspace` |
| Lint | `cargo clippy --workspace --all-targets -- -D warnings` |
| Check the frontend | `docker compose run --rm frontend npm run check` |
| Rebuild the frontend on changes | `docker compose run --rm frontend npx vite build --watch` |

SQL queries are checked against the database when compiling. After changing one, install
`sqlx-cli` and update the saved query data, which lets the project build without a database:

```sh
sqlx migrate run --source crates/db/migrations
cargo sqlx prepare --workspace -- --all-targets
```

## Crates

| Crate | Contents |
|---|---|
| `core` | Shared types: entities, fields, plugins, events, access, cache metadata |
| `db` | Connection and migrations |
| `cache` | In-memory cache, invalidated by tag |
| `auth` | Users, sessions, roles, permissions |
| `entity` | Content types, nodes and taxonomy |
| `media` | Uploaded images and documents |
| `views` | Lists of content, built from filters and sorting |
| `layout` | Menus, blocks and site settings |
| `web` | HTTP routes, and the `rustpal` command |
