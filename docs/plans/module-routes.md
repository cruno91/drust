# Plan: modules add their own pages

Status: **approved** by the owner, with `router()` returning `Result<Router>`. Extra rules: a `Redirect` must be a same-site path (no `//host`, no scheme), and POST routes go through `guard`'s cross-site check.

## The idea

`extend` sits below `web`, so it cannot name `App`, `Visitor` or axum types. Instead `extend` defines a small,
framework-free description of a request and a reply. `web` turns each module route into an axum route, builds the
request from its own state, runs the handler, and turns the reply into a response. All HTTP knowledge stays in `web`.

## Types (all in `crates/extend`; new deps: none, it already has `auth`, `core`, `sqlx`)

```rust
fn Module::routes(&self) -> Vec<Route> { vec![] }          // new, default empty

pub struct Route { path: String, method: Method, requires: Access, handler: Arc<dyn Handler> }
pub enum Method { Get, Post }
pub enum Access { Permission(PermissionId), Check(fn(&AccountPermissions) -> bool) } // no "anyone" variant
#[async_trait] pub trait Handler: Send + Sync { async fn handle(&self, request: Request) -> Result<Reply, RouteError>; }
// plus a blanket impl so a plain `async fn(Request) -> Result<Reply>` works

pub struct Request { account: Account, permissions: AccountPermissions, db: PgPool,
    params: BTreeMap<String,String>,   // from `/thing/{id}`
    query: BTreeMap<String,String>, body: serde_json::Value /* JSON or urlencoded form */ }
pub enum Reply {
    Page { component, props },                  // 200
    Invalid { component, props, errors },       // 422, form shown again
    Redirect(String),                           // 303, same-site paths only
    Cached { component, props, cache: CacheMetadata }, // public GET page, may be cached
}
```

`Route::get(path, access, handler)` and `Route::post(...)` are the only constructors. `access` has no default and no
"everyone" value, so a route cannot forget it (Drupal's `_permission`). A page open to everyone must say so with a
permission that anonymous users hold (such as `access content`). `Request.db` is the pool; content, views and so on are
captured by the module itself, as `WebModule` captures its `db` today. `RouteError` wraps the existing crate errors
(`Entity`, `Auth`, `System`, `Database`) plus `NotFound`/`Invalid`, and maps to the same statuses as `web::Error`.

## How web serves it

- `Modules::routes() -> Result<Vec<Route>>` collects them and refuses a duplicate (same method and path, with
  `{id}` and `{slug}` counted equal) with `Error::DuplicateRoute`. `App::with_modules` calls it, so startup fails.
- Clash with a built-in route: the hand-written routes in `lib.rs` are registered through a tiny helper that records
  normalised paths. A module path equal to a recorded one is refused at startup with `Error::RouteTaken`, instead of
  axum panicking. `router()` therefore returns `Result<Router>` (callers: `main.rs`, tests). Literal-versus-parameter
  overlaps that axum allows (`/node/add` and `/node/{id}`) stay allowed.
- One generic axum handler per route (in new `web/src/module_routes.rs`): takes `Extension<Visitor>`, **checks `requires`
  against the visitor's permissions and returns 403 before the handler runs**, builds `Request`, runs the handler,
  converts `Reply` with `visitor.page / invalid / show` or `Redirect::to`. Module paths must start with `/`, not be `/api`
  or `/assets`, and not end in `/`.
- Module routes are added before the `identify`, `cache_pages` and `guard` layers, so they get exactly the same
  middleware: CSRF/outdated-asset guard, CSP, session identification, error pages, blocks, theme, admin links. The 403
  is turned into the usual error page by `identify`.
- Caching: only `Reply::Cached` carries `CacheMetadata`, so everything else stays uncached, as today. `visitor.show`
  adds the site tag and block tags. Tags are the module's job; `cache_pages` already only serves anonymous GETs, and a
  permission-protected route is never cached for anonymous users because it answers 403.
- Blocks and chrome follow the path, as now (`has_blocks`): pages under `/admin/` get the admin look and theme.

## Frontend

A reply names a component; it must be a Svelte file in `frontend/src/pages` (found by the existing eager glob). A module
crate therefore still needs its `.svelte` file added to `frontend/`. **Out of scope:** module-shipped frontend assets,
a build-time check that a named component exists, routes for other methods (PUT/DELETE), file uploads, route
middleware per route, removing routes at runtime, and moving other built-in pages.

## Proof and tests

Move `GET /admin/reports/logs` (a read-only page that needs only `db`, `VIEW_SITE_REPORTS` and query values) out of
`web/src/reports.rs` into the `system` module in `extend/src/built_in.rs`; same URL, same `AdminLogs` component.

Tests (names are sentences): in `crates/extend/tests` the route set is collected, duplicates between modules are
refused, and a route without a match is not listed twice. In `crates/web/tests`: a test module's page is served inside
the layout with the CSP header and theme; a visitor without the permission gets 403 and the handler is not run; a
logged-in visitor with it gets 200; a POST that returns a redirect works and is refused cross-site by `guard`; a cached
reply is reused for anonymous visitors and dropped when its tag is invalidated; a module path equal to a built-in path
(`/admin/site`) and one equal to another module's path both fail startup; the moved logs page behaves as before
(existing tests still pass). README "Adding a module" gets a "Pages" section.
