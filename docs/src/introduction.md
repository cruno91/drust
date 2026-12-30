# drust

drust is a content management system written in Rust, with a Svelte frontend. It borrows the
ideas that make Drupal good at structured content (content types with fields, taxonomy, views,
roles and permissions, modules and cache tags) and builds them as strongly typed Rust instead of
translating PHP line by line.

## What you get

- **Structured content.** Define content types with fields, organise content with taxonomy, and keep
  a full history of every version with a line-by-line compare.
- **Editorial workflow.** Drafts, review states and transitions you control per role, scheduled
  publishing, and preview links you can share with people who don't have an account.
- **Views.** Build lists of content from filters and sorting, including filters visitors can use.
- **Accounts.** Registration with optional approval, profile fields, roles and fine-grained
  permissions, two-factor login, and single sign-on through OpenID Connect.
- **Search.** Full-text search of published content, language-aware.
- **SEO built in.** Path patterns, automatic redirects when paths change, a sitemap, and Open Graph
  tags on every page.
- **Headless-ready.** A REST API with an OpenAPI description, ETags, cache tags, and signed
  webhooks when content changes.
- **Easy to run.** One Docker Compose file runs a whole production site with automatic TLS. Uploads
  can stay on disk or go to S3, R2 or MinIO.
- **Extensible in Rust.** Modules add permissions, field types, blocks, pages, admin links, status
  checks and scheduled tasks, all checked when the program starts.

## Where to go next

- New here? Start with [Install and run](getting-started.md).
- Setting up a real site? Read [Deploying](production.md) and [Configuration](configuration.md).
- Building a frontend or an integration? See the [REST API](api.md) and
  [Headless frontends](headless.md).
- Want to extend drust? Read [Writing a module](modules.md) and [Architecture](architecture.md).

drust is licensed under the [MIT License](https://github.com/cruno91/drust/blob/main/LICENSE).
