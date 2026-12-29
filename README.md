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

Email is sent by background jobs, so a message that the mail server refuses is tried again up to
five times, with longer waits between tries. A message that never gets through shows up as a failed
job on the status page, where an administrator can see the recipient, the subject and the error.
Messages hold one-time links, so the text of a message waits in the job only until it is sent:
the job is deleted as soon as the mail server accepts the message, and after the last failed try
the text is removed, so a failed job keeps only the recipient, the subject and the error. Until Postgres vacuums its files (and while backups made in the meantime exist), the link can still be found in the database files and in those backups. To send
a failed message again, repeat the action that caused it (for example, ask for a new reset link).
Without `SMTP_URL`, messages are written to the log in full, with their links, which is only meant
for development.

To check that your settings work with a real mail server, run the test that sends through
[Mailpit](https://mailpit.axllent.org), a mail server for development:

```sh
docker run -d --name rustpal-mailpit -p 127.0.0.1:1025:1025 -p 127.0.0.1:8025:8025 axllent/mailpit
MAILPIT_SMTP_URL=smtp://127.0.0.1:1025 MAILPIT_API_URL=http://127.0.0.1:8025 \
  cargo test -p rustpal-mail --test smtp -- --ignored
docker rm -f rustpal-mailpit
```

Without the two variables, the test uses ports 51025 and 58025. It is skipped by `scripts/check.sh`.
It sends one message through `smtp://` (no encryption, no password) and reads it back from
Mailpit's web interface.

`crates/mail/tests/tls.rs` covers `smtps://` and `?tls=required`. Mailpit needs a certificate, which
the real transport must not trust, so the test checks that `Mailer` refuses it and that a message
does arrive when the test authority is trusted for one connection. Make a test authority and a
certificate for `localhost`, then run Mailpit twice, once for each kind of encryption:

```sh
mkdir tls && cd tls
openssl req -x509 -newkey rsa:2048 -nodes -keyout ca.key -out ca.pem -days 30 -subj "/CN=Test CA" \
  -addext "basicConstraints=critical,CA:TRUE" -addext "keyUsage=critical,keyCertSign"
openssl req -newkey rsa:2048 -nodes -keyout key.pem -out leaf.csr -subj "/CN=localhost"
printf 'subjectAltName=DNS:localhost,IP:127.0.0.1\nbasicConstraints=CA:FALSE\nextendedKeyUsage=serverAuth\n' > ext.cnf
openssl x509 -req -in leaf.csr -CA ca.pem -CAkey ca.key -CAcreateserial -out cert.pem -days 30 -extfile ext.cnf
cd ..
# STARTTLS required (use MP_SMTP_REQUIRE_TLS=true instead for TLS on the whole connection)
docker run -d --name rustpal-mailpit-tls -p 127.0.0.1:51027:1025 -p 127.0.0.1:58027:8025 \
  -v "$PWD/tls:/tls:ro" -e MP_SMTP_TLS_CERT=/tls/cert.pem -e MP_SMTP_TLS_KEY=/tls/key.pem \
  -e MP_SMTP_REQUIRE_STARTTLS=true axllent/mailpit
MAILPIT_CA_FILE=$PWD/tls/ca.pem cargo test -p rustpal-mail --test tls -- --ignored starttls
docker rm -f rustpal-mailpit-tls   # then start it again with MP_SMTP_REQUIRE_TLS=true and run `smtps`
```

`MAILPIT_TLS_PORT` and `MAILPIT_API_URL` change the ports (51027 and 58027 by default).

Under People, then Account settings, choose whether visitors can register (and whether an
administrator approves them first) and which profile fields people can fill in.

A profile field that has been saved keeps its ID and type, because people's answers depend on them.
Removing one deletes everybody's answers to it, which the form asks you to confirm, and an import
says how many answers it would delete.
The people list can be searched and is paged. Click a name to see the person's profile fields, read
only, if your role has "See the profile fields of people on their page" as well as "Manage users",
or to delete the account. You choose each
time whether the content they own is kept without an owner or deleted with the account; media they
uploaded always stays. Sessions, tokens, pending links and waiting emails of the account are deleted,
and the audit log keeps the event with the account's number. The last administrator cannot be
deleted. Give a role "Close your own account" to let its people close their own accounts with their
password; their content stays. No role has it by default.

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

Files made by older versions of Rustpal are still accepted. Exports now include `export.json`, which says which
format they are in. A file without it is from before image styles, account settings and themes were exported, so
the site's image styles, account settings and themes that the file does not have are kept, and `--dry-run` says so.
Permissions to publish and archive in such a file are changed into the editorial workflow's transitions, as the
update that added workflows did. A file that has `export.json` is exact: with no image styles it deletes them all,
and with no account settings they go back to the defaults. `--dry-run` warns about image styles being deleted.

## Work on it

| Task | Command |
|---|---|
| Run every check before a commit | `scripts/check.sh` |
| Open every page in a browser, with each theme | `scripts/e2e.sh` (screenshots in `e2e/screenshots/`) |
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

## Themes

A theme is a folder in `frontend/src/themes/`. Its `theme.css` only sets CSS variables, for
`:root[data-theme="<id>"]`; the variables are the ones at the top of `themes/default/theme.css`. It can also
have a `Layout.svelte` that replaces the layout of public pages. List the theme in `themes/index.ts` and
rebuild the frontend. Then choose it under Settings, one theme for the site and one for administration pages.
The server writes the theme on the `<html>` element, so the first paint is right.

## Adding a module

A module is a Rust type that implements `Module` from the `extend` crate. It is compiled into the `rustpal`
program; modules cannot be installed while the site runs. Every method has a default, so a module only
writes what it adds:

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

A module can add:

| Method | Adds |
|---|---|
| `permissions` | Permissions for roles. `SiteDefinition` has the content types, vocabularies and workflows, for permissions that exist once for each |
| `field_types` | Kinds of field for content types |
| `block_types` | Kinds of block |
| `admin_links` | Links in the administration bar, each shown only to people who have its permission. Links with a lower `weight` come first |
| `status_checks` | Lines on the status page |
| `scheduled_tasks` | Work that repeats, such as deleting old rows. Only one server runs a task per interval |
| `routes` | Pages, each with the access it needs (see below) |

To add the module to the site, list it in `added_modules` in `crates/web/src/main.rs`. A site can also pass modules
to `rustpal_web::modules_with` and `App::with_modules` itself, as the tests do.

### Pages

A module adds pages with `routes`, and does not edit `crates/web/src/lib.rs`. Each route has a method (`Route::get`
or `Route::post`), a path, the access it needs, and a handler: an `async fn(Request) -> Result<Reply, RouteError>`.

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

- **Access is required.** There is no way to make a route without it, and the server checks it before the handler
  runs (403 otherwise, shown as the usual error page). A page for everybody needs a permission that anonymous visitors
  have, such as `ACCESS_CONTENT`. The handler gets the account, its permissions and the database in the `Request`, for
  checks that depend on the data (such as the owner of an item).
- **Replies:** `Reply::page` (only for this visitor), `Reply::invalid` (a form again, status 422),
  `Reply::redirect` (status 303, only to a path of this site: `//host` and addresses with a scheme are refused with
  an error; characters that are not ASCII are written as `%XX`) and `Reply::cached` (the same page for every visitor without an account; give it the cache tags of the
  data it shows, and invalidate them with `rustpal_cache::invalidate` when that data changes).
- **Same middleware as every page.** Cross-site `POST` requests are refused, outdated frontends are reloaded, the
  security headers, theme, administration bar and error pages are the same. Pages below `/admin/` have no blocks.
- **Paths are checked at start-up**, with the same matching as the server uses, so the program does not start if
  two pages overlap (`/w/{id}` and `/w/{slug}` or `/w/{*rest}`), if a path overlaps one of the site's own
  (`/admin/site`, `/node/{*rest}`), if it is below `/api`, `/assets` or `/files`, or if it is badly written
  (`/w/:id`, `/w/{id`).
- **Content and views cannot use a module's path.** An alias or a view path that a module page matches is refused
  with "This path is used by the site itself.", in the forms, the API and on import. When a module is added whose
  path an existing alias or view already has, the server logs a warning for each one that it now hides.
- **Frontend:** the component named in the reply is a Svelte file in `frontend/src/pages`, as for any page. A module
  crate cannot bring its own frontend files, and a name with no file shows a blank page.
- Only `GET` and `POST`, JSON bodies (a body with another `Content-Type` gets status 415) and no file uploads
  are supported. For those, add a route to `lib.rs` as before.
  `GET /admin/reports/logs` is an example: it is served by the `system` module in `crates/extend/src/built_in.rs`.

The modules of the crates that come with Rustpal are in `crates/extend/src/built_in.rs`, and the web crate's
is in `crates/web/src/module.rs`.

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
| `system` | Background jobs, scheduled tasks, the log and the status report |
| `extend` | The module API, and the modules of the crates above it |
| `web` | HTTP routes, and the `rustpal` command |
