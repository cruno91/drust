# Architecture

drust is a Cargo workspace. Each crate in `crates/` does one job, which keeps incremental
builds fast and the boundaries clear.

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
| `webhooks` | Signed requests to other websites when content changes |
| `system` | Background jobs, scheduled tasks, the log and the status report |
| `extend` | The module API, and the modules of the crates above it |
| `upgrade` | `drust upgrade`: migrations, module SQL and updates, the setup import, emptying caches |
| `web` | HTTP routes and pages |
| `drust` | The program and its commands, `Site` for sites of their own, and the crates a module needs |

The frontend is a Svelte app in `frontend/`. The server sends each page's data along with the
name of the component to show, and an optional renderer (`docker compose up -d ssr`) turns pages
into HTML on the server.

## How Drupal ideas map to Rust

| Drupal | drust |
|---|---|
| Hooks such as `hook_entity_presave` | Typed events and subscriber traits |
| Plugins (blocks, field types) | Methods on the `Module` trait, registered at start-up |
| Render arrays and cacheability | Typed replies with cache tags |
| Configuration management | `drust export` / `drust import` |
| Permissions and access results | Typed permission IDs and access checks done before every route |
