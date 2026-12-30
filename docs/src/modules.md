# Writing a module

A module is a Rust type that implements `Module` from the `extend` crate. It's compiled into the
`rustpal` program, so modules can't be installed while the site is running. Every method has a
default, so a module only writes what it adds.

## A minimal module

```rust
use std::sync::Arc;
use rustpal_auth::{Permission, PermissionId};
use rustpal_extend::{AdminLink, Module, SiteDefinition};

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
        vec![AdminLink::new("Weather", "/admin/weather", VIEW_WEATHER)]
    }
}
```

To turn it on, add it to `added_modules` in `crates/web/src/main.rs`. A site can also pass modules to
`rustpal_web::modules_with` and `App::with_modules` itself, as the tests do.

## What a module can add

| Method | Adds |
|---|---|
| `permissions` | Permissions for roles. `SiteDefinition` holds the content types, vocabularies and workflows, for permissions that exist once per item |
| `field_types` | New kinds of field for content types |
| `block_types` | New kinds of block |
| `admin_links` | Links in the administration bar, each shown only to people with its permission. Lower `weight` comes first |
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
| `Reply::redirect` | Status 303, only to a path on this site. `//host` and addresses with a scheme are refused, and non-ASCII characters are written as `%XX` |
| `Reply::cached` | The same page for every visitor without an account. Give it the cache tags of the data it shows, and call `rustpal_cache::invalidate` when that data changes |

### What you get for free

Module pages go through the same middleware as every other page: cross-site `POST` requests are
refused, outdated frontends reload, and security headers, the theme, the administration bar and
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

The component named in the reply is a Svelte file in `frontend/src/pages`, like any other page. A
module crate can't bring its own frontend files. If the file is missing, a development build says
which one in the browser console; a live site just shows "This page could not be shown."

### Limits

Only `GET` and `POST` with JSON bodies are supported. Other content types get status 415, and file
uploads aren't supported. For those, add a route to `lib.rs` directly.

## Examples

- `GET /admin/reports/logs` is served by the `system` module in `crates/extend/src/built_in.rs`.
- The modules of the built-in crates are in `crates/extend/src/built_in.rs`, and the web crate's own
  is in `crates/web/src/module.rs`.
