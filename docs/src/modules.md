# Writing a module

A module is a Rust type that implements `Module` from the `extend` crate. It's compiled into the
`drust` program, so modules can't be installed while the site is running. Every method has a
default, so a module only writes what it adds.

## A minimal module

```rust
use std::sync::Arc;
use drust_auth::{Permission, PermissionId};
use drust_extend::{AdminLink, LinkGroup, Module, SiteDefinition};

const VIEW_WEATHER: PermissionId = PermissionId::new("view the weather");

struct Weather;

impl Module for Weather {
    fn id(&self) -> &str { "weather" }
    fn label(&self) -> &str { "Weather" }

    fn permissions(&self, _site: &SiteDefinition) -> Vec<Permission> {
        vec![Permission {
            id: VIEW_WEATHER,
            title: "View the weather".into(),
            provider: "weather".into(),
            restricted: false,
        }]
    }

    fn admin_links(&self) -> Vec<AdminLink> {
        vec![AdminLink::new("Weather", "/admin/weather", VIEW_WEATHER).group(LinkGroup::Reports)]
    }
}
```

To turn it on, add it to the site's `main.rs` with `.module(Weather)` (see
[Starting a site](sites.md)). A module is usually a crate of its own, which depends on `drust` and
uses the crates it re-exports, such as `drust::extend` and `drust::auth`. Code can also pass modules to
`drust_web::modules_with` and `App::with_modules` itself, as the tests do.

## What a module can add

| Method | Adds |
|---|---|
| `permissions` | Permissions for roles. `SiteDefinition` holds the content types, vocabularies and workflows, for permissions that exist once per item |
| `field_types` | New kinds of field for content types |
| `block_types` | New kinds of block |
| `admin_links` | Links in the administration sidebar, each shown only to people with its permission. A link goes in a `group`: `Content`, `Structure`, `People`, `Configuration`, `Reports`, one of the module's own (`LinkGroup::Named`), or `Other` if it names none. Within a group, lower `weight` comes first |
| `status_checks` | Lines on the status page |
| `scheduled_tasks` | Recurring work, such as deleting old rows. Only one server runs a task per interval |
| `routes` | Pages, each with the access it needs (see below) |
| `content_subscribers` | Code that runs when content changes (see [Webhooks and events](webhooks.md#in-rust)) |

## Pages

A module adds pages with `routes`, without touching `crates/web/src/lib.rs`. Each route has a
method (`Route::get` or `Route::post`), a path, the access it needs, and a handler, which is an
`async fn(Request) -> Result<Reply, RouteError>`.

```rust
fn routes(&self) -> Vec<Route> {
    vec![
        Route::get("/weather/{city}", Access::Permission(VIEW_WEATHER), show),
        Route::post("/weather/{city}", Access::Permission(EDIT_WEATHER), save),
    ]
}

async fn show(request: Request) -> Result<Reply, RouteError> {
    let city = &request.params["city"];     // also: request.query, request.body (JSON)
    Ok(Reply::page("Weather", json!({ "city": city })))
}
```

### Access is required

There's no way to make a route without an access rule, and the server checks it before the handler
runs (otherwise it returns 403, shown as the usual error page). A public page needs a permission
anonymous visitors have, such as `ACCESS_CONTENT`.

The handler gets the account, its permissions and the database in the `Request`, for checks that
depend on the data, such as who owns an item.

### Replies

| Reply | Use it for |
|---|---|
| `Reply::page` | A page for this visitor only |
| `Reply::invalid` | Showing a form again with errors (status 422) |
| `Reply::sensitive` | A page that shows a secret once. The browser does not store it, and keeps it in its history only encrypted (over plain HTTP, not at all). It usually answers a `POST`: add a `GET` on the same path that redirects to where the secret belongs, so that a reload or going back does not end at "405 Method Not Allowed" |
| `Reply::redirect` | Status 303, only to a path on this site. `//host` and addresses with a scheme are refused, and non-ASCII characters are written as `%XX` |
| `Reply::cached` | The same page for every visitor without an account. Give it the cache tags of the data it shows, and call `drust_cache::invalidate` when that data changes |

### What you get for free

Module pages go through the same middleware as every other page: cross-site `POST` requests are
refused, outdated frontends reload, and security headers, the theme, the administration sidebar and
error pages all match the rest of the site. Pages below `/admin/` have no blocks.

### Paths are checked at start-up

The program won't start if a module's path:

- overlaps another module page (`/w/{id}` and `/w/{slug}` or `/w/{*rest}`),
- overlaps one of the site's own paths (`/admin/site`, `/node/{*rest}`),
- is below `/api`, `/assets` or `/files`,
- is badly written (`/w/:id`, `/w/{id`).

Content and views can't use a module's path: an alias or view path that matches a module page is
refused with "This path is used by the site itself." in forms, the API and on import. If you add a
module whose path an existing alias or view already uses, the server logs a warning for each one it
now hides.

### The frontend

A module crate brings its own pages. Name their folder in `pages_dir`, and give the page's name with the
module's ID in front:

```rust
fn pages_dir(&self) -> Option<&'static str> {
    Some(concat!(env!("CARGO_MANIFEST_DIR"), "/pages"))
}

async fn show(request: Request) -> Result<Reply, RouteError> {
    Ok(Reply::page("weather/Forecast", json!({ /* ... */ })))   // pages/Forecast.svelte
}
```

`drust frontend` copies the folder into the frontend when the site is built (see
[Starting a site](sites.md#pages)). Pages can use drust's components through `$lib`, but can't add
npm packages:

- `$lib/components/ui/*`: the [shadcn-svelte](https://shadcn-svelte.com) components, such as
  `import { Button } from '$lib/components/ui/button'`;
- `$lib/ui`: drust's own, such as `PageHeader`, `Field`, `Notice`, `ConfirmDialog`, `TableCard` and
  `Pager` (see [Accessibility](accessibility.md#forms));
- Tailwind classes, which follow the theme (`bg-card`, `text-muted-foreground`).

Start each page with `<PageHeader title="…" />`, which sets the browser tab's title, the heading
that focus moves to, and optional breadcrumbs and buttons. Files in folders below `pages/`
are copied too, for components the pages share; only the files at the top are pages.

drust's own modules keep their pages in `frontend/src/pages`, with no ID in front.

If the file is missing, a development build says which one in the browser console; a live site just
shows "This page could not be shown."

### Limits

Only `GET` and `POST` with JSON bodies are supported. Other content types get status 415, and file
uploads aren't supported. For those, add a route to `lib.rs` directly.

## Tables and updates

A module can have its own tables, and code that changes a site's data once when the module changes.
`drust upgrade` runs them, and so does the server when it starts. See
[Upgrading](backups.md#upgrading).

```rust
use drust_extend::{Migration, Stage, Update, UpdateContext, UpdateError, UpdateFn};

impl Module for Weather {
    // ...

    fn schema(&self) -> Vec<Migration> {
        vec![Migration {
            id: "0001_forecasts",
            sql: include_str!("../migrations/0001_forecasts.sql"),
        }]
    }

    fn updates(&self) -> Vec<Update> {
        vec![Update::new("0001_round_temperatures", "Round temperatures", Stage::AfterSchema, round)]
    }

    fn install(&self) -> Option<Arc<dyn UpdateFn>> {
        Some(Arc::new(add_home_town))
    }
}

async fn round(ctx: UpdateContext) -> Result<(), UpdateError> {
    sqlx::query("UPDATE weather_forecasts SET celsius = round(celsius)")
        .execute(&ctx.db)
        .await?;
    Ok(())
}
```

| Method | Runs |
|---|---|
| `schema` | Each SQL file once, in ID order, in a transaction of its own. |
| `install` | Once, when the module is new to a site, after its SQL. |
| `updates` | Once on each site that already had the module. Sites that install it later never run them, since its SQL already makes the tables as they are now. `Stage::AfterConfig` updates run after the setup is imported, for changes that need it. |

Rules:

- **Name your tables after the module**, such as `weather_forecasts`, so that they can't clash with
  drust's or another module's.
- **Never change a SQL file that has run** on a site. The upgrade refuses, because its checksum no
  longer matches. Add the next file instead.
- **IDs** are lower case letters, digits and `_`, and sort in the order they run, so start them with
  a number.
- **Keep updates short.** For work on all content, queue a job with `ctx.enqueue`, so that the site
  serves again while it runs.
- An update that fails stops the upgrade, and runs again next time. Write it so that running it
  twice does no harm.
- Old updates can be deleted once every site has run them. SQL files can't, because new sites need
  them.

## Examples

- `GET /admin/reports/logs` is served by the `system` module in `crates/extend/src/built_in.rs`.
- The modules of the built-in crates are in `crates/extend/src/built_in.rs`, and the web crate's own
  is in `crates/web/src/module.rs`.
