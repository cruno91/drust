# drust

**A content management system written in Rust, inspired by Drupal, with a Svelte frontend.**

drust takes the parts of Drupal that make it great for structured content (content types and
fields, taxonomy, views, roles and permissions, editorial workflows, modules and cache tags) and
rebuilds them as fast, strongly typed Rust.

📖 **[Read the documentation](https://cruno91.github.io/drust/)**

## Highlights

- **Structured content** with custom fields, taxonomy, full revision history and side-by-side compare
- **Editorial workflows** with custom states, scheduled publishing and shareable preview links
- **Views** to build filtered, sorted, searchable lists of content
- **Accounts** with registration, approval, profile fields, two-factor login and OpenID Connect SSO
- **Full-text search** of published content
- **SEO built in:** path patterns, automatic redirects, sitemaps, and Open Graph tags
- **Headless-ready:** a REST API with OpenAPI, ETags and cache tags, plus signed webhooks
- **Config export and import** to move a site's setup between environments
- **One-command production deploy** with Docker Compose and automatic HTTPS
- **Uploads on disk or in S3**, Cloudflare R2 or MinIO
- **Modules in Rust** that add permissions, field types, blocks, pages and scheduled tasks

## Quick start

You need [Rust](https://rustup.rs) and [Docker](https://docs.docker.com/get-docker/).

```sh
cp .env.example .env
docker compose up -d --wait
docker compose run --rm frontend sh -c "npm ci && npm run build"
cargo run -- setup admin   # asks for a password
cargo run                  # http://127.0.0.1:3000
```

Then open <http://127.0.0.1:3000> and log in as `admin`.

To run a real site, see **[Deploying](https://cruno91.github.io/drust/production.html)**.

## Documentation

| | |
|---|---|
| [Getting started](https://cruno91.github.io/drust/getting-started.html) | Install, run, and the command line |
| [Starting a site](https://cruno91.github.io/drust/sites.html) | A site of your own, with drust as a dependency |
| [Configuration](https://cruno91.github.io/drust/configuration.html) | Every environment variable |
| [Building a site](https://cruno91.github.io/drust/content.html) | Content, workflows, accounts, search, themes |
| [REST API](https://cruno91.github.io/drust/api.html) | Reading and writing content, headless frontends, webhooks |
| [Running in production](https://cruno91.github.io/drust/production.html) | Deploying, email, storage, backups and upgrades |
| [Writing a module](https://cruno91.github.io/drust/modules.html) | Extending drust in Rust |

The docs are written in Markdown in [`docs/src`](docs/src). To read them locally:

```sh
cargo install mdbook --version 0.5.4
mdbook serve docs --open
```

## Contributing

Run `scripts/check.sh` before you commit. It runs formatting, migrations, clippy, the tests, the
saved SQL query data and the frontend checks. See
[Working on drust](https://cruno91.github.io/drust/development.html) for the details.

## License

[MIT](LICENSE)
