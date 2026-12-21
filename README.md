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

## Email and accounts

The site sends email to confirm addresses, reset passwords and tell people their password changed.
Set these in `.env`:

| Variable | Meaning |
|---|---|
| `SITE_URL` | The address of the site, such as `https://example.com`. Links in email start with it. Set it in production: without it, links only work on the computer that runs the site. |
| `SMTP_URL` | The mail server, such as `smtps://user:password@mail.example.com:465`, or `smtp://user:password@mail.example.com:587?tls=required`. A password is refused unless the connection is encrypted (or the host is `localhost`). Without it, email is written to the log instead of being sent. |
| `MAIL_FROM` | The address that email comes from. |

Under People, then Account settings, choose whether visitors can register (and whether an
administrator approves them first) and which profile fields people can fill in.

## Use the API

`/api/v1/openapi.json` describes the API for your content types. Published content can be read
without a token. For the rest, create a token on your account page.

```sh
curl http://127.0.0.1:3000/api/v1/content/article
curl http://127.0.0.1:3000/api/v1/content/article \
  -H "Authorization: Bearer $TOKEN" -H "Content-Type: application/json" \
  -d '{"title": "Hello", "fields": {"body": "<p>Hi</p>"}}'
```

## Move a site's setup

Content types, taxonomy vocabularies, views, menus, blocks, settings, account settings and roles can be moved to
another site as files. Content, users and uploads stay where they are.

```sh
cargo run -- export config/
cargo run -- import config/ --dry-run   # shows what would change
cargo run -- import config/             # asks first; --yes skips the question
```

Import makes the site the same as the files, so it also deletes what is not in them.

## Work on it

| Task | Command |
|---|---|
| Run every check before a commit | `scripts/check.sh` |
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
| `api` | REST API |
| `cache` | In-memory cache, invalidated by tag |
| `auth` | Users, sessions, roles, permissions, links sent by email |
| `mail` | Sending email |
| `entity` | Content types, nodes and taxonomy |
| `media` | Uploaded images and documents |
| `transfer` | Export and import of a site's setup |
| `views` | Lists of content, built from filters and sorting |
| `layout` | Menus, blocks and site settings |
| `web` | HTTP routes, and the `rustpal` command |
