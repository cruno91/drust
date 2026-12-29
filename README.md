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

Uploads are kept in the `media` folder. Back it up together with the database. To keep them in S3
instead, see "File storage" below.

## Email and accounts

The site sends email to confirm addresses, reset passwords and tell people their password changed.
Set these in `.env`:

| Variable | Meaning |
|---|---|
| `SITE_URL` | The address of the site, such as `https://example.com`. Links in email start with it. Set it in production: without it, links only work on the computer that runs the site. |
| `WEBHOOKS_ALLOW_PRIVATE` | `1` lets webhooks use `http` and addresses inside your network. For development only. |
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

### Two-factor login and single sign-on

Both need `SECRET_KEY` in `.env`: 32 random bytes in base64, made with `openssl rand -base64 32`.
It encrypts the secrets that the site has to read again (the codes of authenticator apps and the
client secrets of providers). Without it, the status page warns and these features stay off. If you
lose the key, nobody's authenticator app works any more: remove the second step for each person
with `rustpal reset-two-factor NAME`, or from People, and they set it up again.

**Two-factor login.** People set up an authenticator app on their account page (Two-factor login).
They get ten recovery codes, shown once and kept only as hashes; each works once. The password is
checked first, then a code, and only then does a session start. Entering codes is limited like
entering passwords. Under People, then Account settings, an administrator chooses roles that must
use it: people with those roles are sent to set it up and cannot do anything else until they have.
An administrator can remove someone's second step from People (the action is written to the audit
log). A password reset does not skip the code. API tokens are not affected: they are separate
credentials that people can limit and delete themselves.

**Single sign-on.** Under People, then Single sign-on, an administrator adds OpenID Connect
providers (Google, Microsoft Entra ID, Okta, Keycloak and others): the address of the provider,
the client ID and the client secret. Register the redirect address that the page shows
(`SITE_URL/user/sso/<id>/callback`) with the provider. SAML is not supported.
- A person is matched by the provider's identity. The first time, an account with the same email
  address is used if the provider says the address is verified and the account is active and
  confirmed. Otherwise people link a provider themselves, from their account page while logged in.
- Someone without an account gets one only if the registration setting allows it (with approval
  too), and only with a verified email address.
- Everything that goes wrong shows the same page, so nobody can find out which accounts exist.
- People who sign in through a provider are not asked for a code or to set one up: the
  provider's own second step applies. Providers are not part of an export.

## Manage content

Under Content, the list has paging (50 items a page), a title search, and filters for type and state.
It shows what you may edit, and what you may see because you hold a workflow transition out of its
state: a role with the "restore" transition sees archived content, and nothing more. Choose items
and publish, change their state or delete them in one go. Each item is checked as a single change
would be; the page then says what was done and what was refused, and why. At most 100 items at a
time.

The transition rule applies to content pages, the content list, history and the API. Views, menus and the
editor's link search still use the plain access check, so a role that only holds such a transition does
not find that content there.

A content type or vocabulary can be deleted from its own page, but only when nothing uses it: no
content or terms, no field of another type, profile field or view that refers to it. The page says
what uses it. Its permissions are removed from the roles. A page of history has 50 versions.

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
without a token. For the rest, create a token on your account page. Lists take a `limit` from 1 to
100; a larger one is refused with 400.

```sh
curl http://127.0.0.1:3000/api/v1/content/article
curl http://127.0.0.1:3000/api/v1/content/article \
  -H "Authorization: Bearer $TOKEN" -H "Content-Type: application/json" \
  -d '{"title": "Hello", "fields": {"body": "<p>Hi</p>"}}'
```

## Paths, redirects, sitemap and search tags

- **Redirects.** When the path of published content changes, the old path redirects (301) to the content, wherever
  it is then. Under Redirects (`/admin/config/redirects`, permission "Manage redirects") administrators also add
  redirects by hand. A redirect cannot loop or lead to another redirect, cannot take the path of a page of the site,
  a view or content, and only leaves the site when an administrator enters an `https://` address. Redirects are
  looked up last, after content, views and the pages of modules, and are not part of an export. A redirect to content is only followed by visitors who may view that content; for everyone else the old path is a 404. Editors cannot give content a path that a redirect uses; only people who manage redirects can, and that replaces the redirect and is logged. The API follows the same rules: `/api/v1/route` answers an old path with `{"kind": "redirect", "url", "status"}`, and every content item has a `meta` object (title, description, canonical, image, noindex) with what the page head has.
- **Path patterns.** A content type can have a pattern such as `/blog/[year]/[title]`. Tokens: `[title]`, `[type]`,
  `[year]`, `[month]`, `[day]` (from the date the content was made) and `[field:field_id]` (the first value of a
  text, list, number or date field). Parts are made lower case with hyphens, accents removed (`Ærø café!` becomes
  `aero-cafe`), and a number is added when the path is taken (`-2`, `-3`). The content form offers "Make the path
  from the title". On the content type, "Update all paths" queues a job that gives existing content its pattern
  path in batches; the old paths redirect.
- **Sitemap.** `/sitemap.xml` lists published content that anonymous visitors may view, with its last change, using
  `SITE_URL`. Past 50,000 addresses it becomes a list of `/sitemap/1.xml`, `/sitemap/2.xml` and so on. Content
  types can be left out, and so can single pages ("Ask search engines to leave this page out"). `/robots.txt` names
  the sitemap. Both are cached and change with the content.
- **Tags for search engines and sharing.** The server writes the title, description, canonical link, Open Graph and
  Twitter card tags into the head of every content page, with or without server-side rendering. A content type picks
  a text field for the description and an image field for the shared image, and can have a field of the type
  "Search and sharing" for a title, a description and "leave out of search engines" on each page.

Lists take `filter[field][op]=value` (`eq`, `gte`, `lte`, `contains`), `sort=-created,title`, `q=words` (the same
search as the search page, best matches first), `page[offset]=`, `fields=title,body` and `include=tags,related.author`
(two levels, at most 50 items, only what the caller may see; the rest stays an ID). Other routes: `/api/v1/route?path=/about`
(content or a view at a path), `/menus/{id}`, `/site` and `/views/{id}`. Answers without a token carry an `ETag`
(`If-None-Match` gives 304) and a `Cache-Tag`. `/views/{id}` takes the filters that the view exposes, by their keys
in the query. An answer over 16 MB is a 413 that says so: ask for fewer items with `limit`, `include` or `fields`.
`/api/v1/openapi.json` describes all of it, caching headers included.

```sh
curl 'http://127.0.0.1:3000/api/v1/content/article?filter[seats][gte]=10&sort=-created&include=tags'
```

## React to content changes

Every save or delete of content writes an event (`content.created`, `updated`, `published`,
`unpublished`, `deleted`) to the job queue in the same transaction, so a change that is rolled back
sends nothing. A save always queues one small job; it ends at once when no subscriber wants the event. There are two ways to use them:

- **Webhooks:** at `/admin/config/webhooks` (permission `administer webhooks`) add an address and choose
  events and content types. Each request is signed as the [Standard Webhooks](https://www.standardwebhooks.com)
  specification says (`webhook-id`, `webhook-timestamp`, `webhook-signature`) and holds no field values:
  fetch the content through the API. Addresses must be `https` and on the public internet (any port is allowed); redirects are not
  followed. A retry of an event keeps its `webhook-id`, so receivers can drop repeats. Failed requests are tried again, and the last 100 of each webhook are shown. Secrets are shown
  once, and are stored encrypted with `SECRET_KEY`. Webhooks are not part of an export.
  Changes to webhooks are not written to an audit log yet.
- **In Rust:** return a `ContentSubscriber` from `Module::content_subscribers`. Each subscriber gets its own
  job, so one that fails never holds up another. Events are not batched.

## Search

Published content can be searched at `/search` (needs the permission to view content). The index holds the live version of
published content only: title (most weight), text fields and list labels, and term names. Drafts, unpublished content and a
draft waiting beside a live page are never in it, so everyone, administrators included, sees the same results and counts. It is
kept up to date when content is saved, and rebuilt by the background job `search.reindex` (queued by the migration, by an
import, and when a term, content type or the search language changes). Words are matched as the site's **Language of search**
says (Settings): `simple` matches exact words, `english` also finds "running" for "run". The status page shows how much of the
published content can be found.

Views can have filters that visitors choose (words, a term, a field value, a range of dates or numbers). The values are in the
address, such as `/news?q=tide&day_from=2026-01-01`. A bad value is ignored. Pages that depend on typed words are not cached. A view can sort by
**best match**, if it has a filter on words, or one that visitors fill in. Words that say nothing to search for (only signs, or only very common words) filter nothing.

`/search` is the path of a page of the site. Content or a view that already has this path is hidden by it after an upgrade (the server logs a warning at start), and new content and views cannot use it.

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
update that added workflows did. A file that has `export.json` is exact for image styles and account settings: with no image styles it
deletes them all, and with no account settings they go back to the defaults. `--dry-run` warns about image
styles being deleted. Workflows are the exception, whatever the format: a file with no workflow at all keeps
the site's own workflows, and a file with at least one workflow makes the site's workflows the same as the
file's (and refuses to delete one that content types still use).

## File storage

By default uploads go to the folder in `MEDIA_DIR` (`media`), which only works for a single server. To share
them between servers, or to keep them off the server's disk, set `STORAGE_URL` to a bucket in S3 or in anything
that speaks S3, such as Cloudflare R2 or MinIO:

```sh
STORAGE_URL=s3://my-bucket/rustpal   # the folder after the bucket is optional
AWS_ACCESS_KEY_ID=...
AWS_SECRET_ACCESS_KEY=...
AWS_REGION=eu-west-1                 # R2 wants "auto"
AWS_ENDPOINT=https://<account>.r2.cloudflarestorage.com   # leave out for Amazon S3
# AWS_ALLOW_HTTP=true                # only for a MinIO on your own network without TLS
```

The usual `AWS_*` variables of the AWS tools are read (and on Amazon, an instance role works too). The bucket must
already exist. At start-up the program writes and removes a small file there, and stops with the reason (the bucket,
the endpoint and the answer, never the keys) if it cannot. The status page repeats the check and the log says why it failed. Files that
are already in `media` are not moved: copy them into the bucket with the tool of your choice (the file names are
the same) before switching. Without `STORAGE_URL`, nothing changes.

The test of this runs against a MinIO server that the script starts and removes again, on port 59000
(`MINIO_PORT` changes it): `scripts/test-s3.sh`. It is skipped by `scripts/check.sh`, because it needs Docker to
pull an image. (MinIO no longer publishes images of its own, so the script uses Chainguard's build.)

## Running in production

The `Dockerfile` builds the program (with the browser files in it) and, as a second target, the page renderer.
`deploy/compose.yaml` runs a whole site on one server: Postgres, Rustpal, the renderer, and
[Caddy](https://caddyserver.com), which gets a TLS certificate from Let's Encrypt and takes the traffic.
It is separate from `compose.yaml`, which is for developing.

```sh
cp deploy/.env.example deploy/.env    # then edit it: domain, passwords, SECRET_KEY, email
alias site='docker compose -f deploy/compose.yaml --env-file deploy/.env'
site up -d --build
site run --rm rustpal setup admin     # asks for a password
```

Point the domain's DNS at the server first, and keep ports 80 and 443 open. A setting that `deploy/.env` leaves
empty counts as not set. The program has no health check (the image has no shell), so for the seconds that
migrations take, Caddy answers 502; this stops by itself. The image is about 95 MB, runs as
a user that is not root (uid 65532) and has no shell. Only Caddy publishes ports; Postgres and the renderer are
not reachable from outside.

What each setting does:

| Setting | In production |
|---|---|
| `SITE_URL` | The compose file builds it from `SITE_DOMAIN` (`https://example.com`). Links in email and redirects start with it, so it must be the address people really use. |
| `BEHIND_PROXY` | Set it (the compose file does) only when every request comes through a proxy that sets `X-Forwarded-For`, as Caddy does. It makes login limits count the visitor's address, not the proxy's. If the program is reachable directly as well, anyone can fake their address: do not set it then. |
| `SECRET_KEY` | 32 random bytes in base64 (`openssl rand -base64 32`) that never change. It encrypts what the site must be able to read back, such as the signing secrets of webhooks. Without it, webhooks are off and the status page says so. Keep it with your backups: losing it makes what it encrypted unreadable, and webhooks then need new secrets. |
| Secure cookies | On by default: the session cookie is marked `Secure`, so it only works over HTTPS. Never set `INSECURE_COOKIES` in production. |
| `SMTP_URL`, `MAIL_FROM` | Your mail server; see "Email and accounts". Without them email is only written to the log, and nobody can reset a password. |
| Storage | The `media` volume, or S3 with `STORAGE_URL`; see "File storage". |

**Backups.** Everything is in the database and the uploads. Make a copy of the database every night, and keep
`SECRET_KEY` and `deploy/.env` somewhere safe as well:

```sh
site exec -T db pg_dump -U rustpal -Fc rustpal > rustpal-$(date +%F).dump
```

To restore into an empty database: `site exec -T db pg_restore -U rustpal -d rustpal --clean --if-exists < rustpal-2026-12-28.dump`.
Uploads in the `media` volume are copied with
`docker run --rm -v deploy_media:/media -v "$PWD:/backup" alpine tar czf /backup/media.tgz -C /media .`
(the volume's name starts with the folder that holds the compose file); in S3, use the bucket's own versioning
or copies. Try a restore on another machine now and then, because a backup that was never restored is a guess.

**Pinned images.** Every base image in the `Dockerfile` and `deploy/compose.yaml` is named by its digest, so a
rebuild of the same commit gives the same image. To update one, pull the tag and read its digest
(`docker buildx imagetools inspect node:24-slim`), then replace the part after `@` in every place the image appears,
build, and run the checks. The GitHub actions are pinned to commits in the same way, with the version in a comment.

**Upgrading.** Pull the new code, then `site up -d --build`. The program brings the database up to date every time
it starts (migrations run in one go before it listens), so take a backup first: migrations are not undone by
going back to older code. Rebuild the renderer together with the program, because they share the pages. The log page and the status page show whether the start went well.

## Checks on every push

`.github/workflows/check.yml` runs `scripts/check.sh` against a Postgres service and then the browser test
(`scripts/e2e.sh`), on every pull request and every push to `main`, and fails if the commit left `.sqlx` (new files too) or formatting out of
date. To switch it on, put the repository on GitHub (nothing else is needed: the workflow uses no secrets). The
first run takes a while, because the build is not cached yet. Screenshots of a failed browser test are kept as
an artifact of the run.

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

## Scheduling, preview links and comparing versions

- **Scheduled changes.** On the content page, "Schedule and share" plans a change, such as publishing or archiving, for the newest version at a time you choose. A task that runs every 30 seconds makes it, so it happens within about a minute of the time. The change is tied to the version that was approved, so a draft saved later keeps waiting beside it. When it runs, the site checks again that the person who scheduled it still has an active account, may edit the content, and may use that transition. If not, nothing is changed and the reason shows on the page. Every outcome is written to the log, and a change that is made appears in the history with the note "(scheduled)".
- **Preview links.** The same page makes a link, for 1 to 30 days, that shows the newest version to anyone who has it, including a draft. Only a hash of the link is stored, so it is shown once. Links can be stopped at any time. Their pages ask search engines to stay away, are never cached, and send no referrer. A link that is wrong, old or stopped gives the same "not found" page.
- **Preview before saving.** The edit form has "Preview in a new tab". It checks and shows the page as it would be, and saves nothing.
- **A takedown is for what is live.** A plan that publishes an approved version never replaces a version that was published after it: it fails and says why. A plan that takes the content offline (archive, unpublish) is made to whatever version is live when the time comes.
- **Headless sites.** Set a "Preview address" on a content type, such as `https://www.example.com/preview/{token}?path={path}`. It must be `https://` (or `http://localhost`) and may only use `{token}` and `{path}`. The "Open preview" button on the schedule page makes a link that works for one hour and opens that address; the token and the path are URL-encoded, and `{path}` has no leading slash. The frontend reads the content with `GET /api/v1/preview/{token}`, which needs no access token, returns the newest version, is never cached, and gives the same 404 for wrong, old and stopped links. Planned changes are made with `POST /api/v1/content/{type}/{id}/schedule` (`If-Match` with the version, `transition`, and `run_at` as RFC 3339 with an offset) and cancelled with `DELETE .../schedule/{schedule}`. People who may change the content see `schedules` on the item. Preview tokens are left out of request logs (`/preview/[token]`) at every log level.
- **Compare versions.** On the history page, choose an older and a newer version and compare them: the title, the path and every field, line by line.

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
  crate cannot bring its own frontend files, and a name with no file shows a page that says which file is missing
  (in the browser's console). Only a development build shows visitors which file; on a live site they read
  "This page could not be shown."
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
| `webhooks` | Signed requests to other websites when content changes |
| `system` | Background jobs, scheduled tasks, the log and the status report |
| `extend` | The module API, and the modules of the crates above it |
| `web` | HTTP routes, and the `rustpal` command |
