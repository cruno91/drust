# Plan: closing the gaps with Drupal

Rustpal covers most of Drupal core's content features, but several are thinner than Drupal's.
This plan closes those gaps in seven workstreams, each done by one worker agent in its own Git
worktree. A coordinator merges the results into `main`.

**If you are a worker:** read sections 1 to 4 completely, then your own workstream in section 5.
Do not start coding before you have read them. Everything you need is in this document and in
the code it points to.

## Contents

1. The workstreams and their order
2. Setting up your worktree (do this first)
3. How the code is organised
4. Rules for all work
5. Workstreams: A Accounts and email, B Field types, C Image styles, D Jobs, logs and status,
   E Views displays, F Custom workflows, G Themes and the module API
6. For the coordinator: merging

---

## 1. The workstreams and their order

| ID | Workstream | Wave | Migration file | Postgres port | Worktree name |
|---|---|---|---|---|---|
| A | Accounts and email | 1 | `0014_accounts.sql` | 55441 | `accounts` |
| B | Field types | 1 | none | 55442 | `fields` |
| C | Image styles and focal points | 1 | `0015_image_styles.sql` | 55443 | `images` |
| D | Jobs, logs and status | 1 | `0016_system.sql` | 55444 | `system` |
| E | Views displays and relationships | 2, after B is merged | none | 55445 | `views` |
| F | Custom workflows | 2 | `0017_workflows.sql` | 55446 | `workflows` |
| G | Themes and the module API | 3, after all others are merged | `0018_themes.sql` only if needed | 55447 | `modules` |

Workstreams in the same wave run at the same time, in separate worktrees. They will touch some of
the same files, such as `crates/web/src/lib.rs` (routes) and `frontend/src/lib/Layout.svelte`
(admin links). That is expected: the coordinator resolves those conflicts when merging. Keep your
changes to shared files small and local (add lines; do not reorder or reformat what is there) so
that merging stays easy.

Use **only your own migration number** from the table. Never edit an existing migration file.

---

## 2. Setting up your worktree (do this first)

Several workers run on the same computer at once. If you share a database, a port or a build
folder with another worker, both of you get confusing failures. Follow these steps exactly.

### 2.1 Your own Postgres server

The site owner's real database runs in the Docker container `rustpal-db-1` on port 55433.
**Never connect to it, change it or stop it.** Start your own server on your port from the table
(replace `<name>` and `<port>`):

```sh
docker run -d --name rustpal-pg-<name> -e POSTGRES_USER=rustpal -e POSTGRES_PASSWORD=rustpal \
  -p 127.0.0.1:<port>:5432 postgres:18
docker exec rustpal-pg-<name> pg_isready -U rustpal   # repeat until it says "accepting connections"
```

Then create `.env` in the root of your worktree (it is ignored by Git; never commit it):

```sh
DATABASE_URL=postgres://rustpal:rustpal@127.0.0.1:<port>/rustpal
INSECURE_COOKIES=1
```

The SQL queries are checked against this database when compiling, and every test creates and
removes its own database on this server. If a container with your name already exists (because
you are continuing earlier work), start it with `docker start rustpal-pg-<name>` instead.

### 2.2 Never use the shared Compose project

Do not run `docker compose up`, `docker compose run` or `docker compose down` in your worktree.
Compose would try to start a second database on the owner's port. For the frontend, use plain
`docker run` (shown in `scripts/check.sh`).

### 2.3 Check that everything works before changing anything

```sh
scripts/check.sh
```

The first run takes several minutes: it installs `sqlx-cli` into `target/tools` and builds
everything. It must end with "All checks passed." If it does not, report that to the coordinator
before you change anything.

`scripts/check.sh` runs, in order: `cargo fmt`, migrations, `cargo clippy` with warnings as errors,
all tests, `cargo sqlx prepare` (saves query data to `.sqlx/`, which must be committed), an offline
build, and the frontend's type check and build. **Run it before every commit**, and commit only when
it passes. While working, faster checks are fine:

```sh
cargo check --workspace --tests           # after every edit
cargo test -p rustpal-<crate>             # the crate you are working on
SKIP_FRONTEND=1 scripts/check.sh          # everything except the frontend
```

After adding or changing a migration, run
`target/tools/bin/sqlx migrate run --source crates/db/migrations` (or `sqlx migrate run ...` if it
is on your PATH) before compiling, because the query checks need the new tables.

---

## 3. How the code is organised

Rustpal is a content management system in Rust, inspired by Drupal. It is a Cargo workspace in
`crates/`, with a Svelte 5 frontend in `frontend/`. Postgres 18 stores everything.

### 3.1 Crates

| Crate | Contents | Key files |
|---|---|---|
| `core` | Shared types: `FieldValue`, `FieldType`, `Plugin`, `PluginRegistry`, `Access`, `CacheMetadata`, `Html` (sanitised HTML), events, `Renderable` | `field.rs`, `html.rs`, `access.rs`, `plugin.rs` |
| `db` | Connection and all migrations | `migrations/*.sql`, `src/lib.rs` (`MIGRATOR`, `connect`) |
| `cache` | Page cache invalidated by tags across servers | `src/lib.rs` (`Cache`, `Snapshot`, `invalidate`) |
| `auth` | Users, sessions, roles, permissions, login limits, API tokens | `user.rs`, `role.rs`, `role_store.rs`, `permission.rs`, `account.rs`, `login_limit.rs`, `api_token.rs` |
| `entity` | Content types, nodes, revisions, moderation states, taxonomy, references, configuration storage | `content.rs`, `content_type.rs`, `node.rs`, `field_types.rs`, `access.rs`, `taxonomy.rs`, `references.rs`, `config.rs`, `store.rs`, `state.rs` |
| `views` | Lists of content at their own path | `view.rs` (types and checks), `query.rs` (SQL), `store.rs` |
| `media` | Uploaded images and documents | `library.rs`, `media.rs`, `image.rs`, `access.rs` |
| `layout` | Menus, blocks, site settings | `menu.rs`, `link.rs`, `block.rs`, `block_types.rs`, `site.rs`, `layout.rs` |
| `transfer` | Export and import of configuration | `snapshot.rs`, `import.rs`, `references.rs` |
| `api` | REST API with an OpenAPI 3.1 document | `content.rs`, `write.rs`, `openapi.rs`, `library.rs`, `caller.rs`, `problem.rs` |
| `web` | Axum server, Inertia pages, the `rustpal` command | `lib.rs` (routes), `visitor.rs`, `middleware.rs`, `node.rs`, `admin.rs`, `layout.rs`, `media.rs`, `views.rs`, `taxonomy.rs`, `session.rs`, `account.rs`, `setup.rs`, `main.rs` |

Dependencies point one way: `core` ← `cache`, `auth` ← `entity` ← `views`, `media` ← `layout` ←
`transfer`, `api` ← `web`. Never add a dependency that points back up this chain.

### 3.2 How a page works

1. `crates/web/src/lib.rs` maps the URL to a handler. Middleware in `middleware.rs` runs first:
   `guard` (refuses cross-site changes, sets the content security policy), `cache_pages` (serves
   cached pages to anonymous visitors), and `identify` (loads the user, roles and blocks into a
   `Visitor`).
2. The handler takes `Extension(visitor): Extension<Visitor>` and `State(app): State<App>`, checks
   access, loads data, and returns `visitor.page("ComponentName", json!({...}))`. Svelte then shows
   `frontend/src/pages/ComponentName.svelte` with those props. Use `visitor.show(&renderable)` for
   public pages that can be cached; it attaches `CacheMetadata`.
3. Forms post JSON with Inertia (`router.post(url, data)` or `useForm`). On success the handler
   returns `Redirect::to(...)` (303). On a validation error it returns
   `visitor.invalid("Component", props, &errors)`, where `errors` maps a form field name to a
   message, and the page shows `errors.<field>`.
4. Errors: `crates/web/src/error.rs`. `Error::Denied` gives 403, `Error::NotFound` 404. Errors from
   the other crates convert with `?`.

Read `crates/web/src/node.rs` and `frontend/src/pages/NodeForm.svelte` once: they show nearly every
pattern.

### 3.3 Patterns to reuse

- **Configuration** (content types, views, menus, settings) is JSON in the `config` table, read and
  written with `rustpal_entity::config::{list, get, create, update, put, delete}`. `update` refuses
  with `Error::Conflict` if the stored item is no longer the `original` the form started from. Forms
  that edit configuration send `{ "original": ..., "changed": ... }`; see
  `frontend/src/pages/AdminType.svelte` and `admin::update_type`.
- **Validation** returns `rustpal_entity::Error::Invalid(BTreeMap<field, message>)`, built with
  `Error::invalid(field, message)` for one field. Checks that do not need the database are plain
  functions or methods that take what they need, such as `ContentType::check(field_types,
  vocabularies)` and `View::errors(known, permissions)`. Keep it that way: `transfer::import` runs
  the same checks against configuration that is not saved yet.
- **Access** returns `rustpal_core::Access`, which carries `CacheMetadata`. Combine checks with
  `.and()` and `.or()`. Check permissions with `visitor.permissions.check(&PERMISSION)` or
  `visitor.require(&PERMISSION)?`. New permissions are `PermissionId::new("lower case words")`
  constants plus a `permissions()` function in the crate. Every crate's `permissions()` is collected
  in `crates/transfer/src/import.rs` (`defined_permissions`): add yours there.
- **Caching**: public pages are cached for anonymous visitors and invalidated by tags such as
  `node:5`, `view:news`, `menu:main`, `roles`, `site`. When you change data that a cached page shows,
  call `rustpal_cache::invalidate(&mut tx, &[tags])` in the same transaction.
- **Plugins**: field types (`entity/src/field_types.rs`) and block types
  (`layout/src/block_types.rs`) are `Plugin` implementations in a `PluginRegistry`.
- **SQL**: use `sqlx::query!`, `query_scalar!` and `query_as!` so queries are checked when
  compiling. Use `QueryBuilder` only for queries built from user choices (see
  `views/src/query.rs`), and only ever put values in with `push_bind`.
- **Transfer**: `crates/transfer/src/snapshot.rs` has `is_known(name)`, which lists the
  configuration names that export and import handle. New kinds of configuration must be added there,
  and `transfer/tests` must cover them.

### 3.4 Tests

- Database tests use `#[sqlx::test(migrator = "rustpal_db::MIGRATOR")] async fn name(db: PgPool)`,
  which gives each test an empty, migrated database. Integration tests go in `crates/<crate>/tests/`,
  start with `#![allow(clippy::unwrap_used)]`, and may use `unwrap()`.
- HTTP tests are in `crates/web/tests/http.rs`. Its `Client` helper has `Client::site(&db)` (a site
  with an `admin` user), `log_in(name)`, `get(url)` and `post(url, json)`, and `Reply` gives
  `status`, `location`, `cookie` and `props()`. Add tests there for every new page and every
  permission check.
- API tests are in `crates/api/tests/`, with helpers in `common/mod.rs`. `site.check(path, &body)`
  checks a response against the OpenAPI document.
- Name tests after the behaviour, as a sentence: `wrong_credentials_are_refused`.

---

## 4. Rules for all work

### 4.1 Rust

- Edition 2024. No `unwrap()`, `expect()` or `panic!` outside tests; clippy enforces it.
- Library errors use `thiserror`. Propagate with `?`.
- Never hold a `std::sync::Mutex` guard across `.await`.
- No `HashMap<String, Box<dyn Any>>` or similar. Use enums and structs. `serde_json::Value` is fine
  only at boundaries: JSON from forms, the API, and plugin settings.
- Comments explain *why*, not what. Doc comments (`///`) on public items say what they are for, in
  plain words. Match the style of the code around you.
- Prefer small functions and early returns. Do not add layers, traits or wrappers that nothing needs
  yet.

### 4.2 Security

- Check access on the server for every page and every change. The frontend hiding a button is not a
  check.
- Treat everything from requests, the database and files as untrusted. HTML must go through
  `rustpal_core::Html`, which removes anything unsafe.
- Never build links in emails or redirects from the request's `Host` header. Use the configured
  `SITE_URL` (workstream A adds it).
- Store secrets (tokens, reset links) only as SHA-256 hashes, as `auth/src/user.rs` does for
  sessions.
- Never say whether an account or email address exists to someone who is not logged in.

### 4.3 Frontend

- Svelte 5 with runes (`$state`, `$derived`, `$props`), TypeScript, Inertia.
- Reuse `Field.svelte` for labelled inputs, `Title.svelte` for page titles, and the CSS in
  `app.css` (classes `field`, `card`, `row`, `check`, `muted`, `error`, `plain`, `secondary`,
  `danger`, `scroll`). Do not add a CSS framework.
- Every input needs a label. Errors appear next to their field with `role="alert"`. Pages must not
  scroll sideways at 375 pixels wide.
- Shared types are in `frontend/src/lib/types.ts`.

### 4.4 Words on screen

Write for people who build sites, not for programmers. Use plain, short sentences in sentence case:
"Choose a vocabulary.", not "Vocabulary selection is required". Say what to do, not what went
wrong in system terms. Match the existing pages.

### 4.5 Git

- Work only on the branch Orca created for your worktree. Never switch to `main`, merge, rebase or
  push. Never edit files outside your worktree.
- Commit in small, working steps, each passing `scripts/check.sh`. Commit messages: a short
  imperative title, then a short paragraph in plain words saying what changed and why. End every
  commit message with this line:

  ```
  Co-Authored-By: Claude Sonnet 5.5 <noreply@anthropic.com>
  ```

- Commit the `.sqlx/` changes that `scripts/check.sh` makes.

### 4.6 When you are stuck or unsure

If this plan is unclear, contradicts the code, or something outside your workstream blocks you,
ask the coordinator instead of guessing. Do not quietly cut scope: if you cannot finish part of
your workstream, say so in your report.

### 4.7 Your report

When you finish, report:

1. What you built, by item in your workstream's checklist, and anything you did not do.
2. Where you changed the design in this plan, and why.
3. The output of the last `scripts/check.sh` run (the test count and "All checks passed").
4. The commits on your branch (`git log --oneline main..HEAD`).
5. Shared files you changed (routes, `Layout.svelte`, `visitor.rs`, `types.ts`, `import.rs` and so
   on), so the coordinator can merge them.
6. Anything the coordinator should check by hand.

Then stop your Postgres container: `docker stop rustpal-pg-<name>` (do not remove it).

---

## 5. Workstreams

Each workstream lists the goal, the design, a checklist, the tests that are required, and what is
out of scope. The checklist is the definition of done.

### A. Accounts and email

**Goal:** people can register (if the site allows it), verify their email address, reset a
forgotten password, change their password and email address, and have profile fields. Sites can
send email.

**Design**

1. **New crate `crates/mail`** (`rustpal-mail`), depending only on `lettre`, `tokio`, `thiserror`
   and `tracing`. Add `lettre = { version = "0.11", default-features = false, features = ["builder",
   "smtp-transport", "tokio1", "tokio1-rustls", "rustls-platform-verifier"] }` to the workspace
   (check the exact feature names with `cargo info lettre`).

   ```rust
   pub struct Message { pub to: String, pub subject: String, pub text: String }

   /// Sends email. Cheap to clone.
   #[derive(Clone)]
   pub struct Mailer { /* from address and an enum Transport { Smtp(..), Log, Memory(..) } */ }

   impl Mailer {
       /// SMTP if `SMTP_URL` is set (such as `smtp://user:pass@host:587`), otherwise `Log`.
       /// `MAIL_FROM` is the sender address.
       pub fn from_env() -> Result<Self>;
       /// Writes messages to the log instead of sending them. For development.
       pub fn log(from: &str) -> Self;
       /// Keeps messages in memory, for tests. Returns the mailer and its outbox.
       pub fn memory() -> (Self, Outbox);
       pub async fn send(&self, message: Message) -> Result<()>;
   }
   pub struct Outbox { /* Arc<std::sync::Mutex<Vec<Message>>> */ }
   impl Outbox { pub fn messages(&self) -> Vec<Message>; }
   ```

   Plain-text email only. The `Log` transport logs the whole message at `info`, so links can be
   followed in development.

2. **Site address.** Add `SITE_URL` (such as `https://example.com`) to the `App`. Links in email use
   it. In `main.rs`, default to `http://{ADDRESS}` when it is not set, and log a warning that links
   in email will only work locally. Add `SITE_URL` and the mail variables to `.env.example` with
   comments.

3. **Migration `0014_accounts.sql`:**

   ```sql
   ALTER TABLE users ADD COLUMN email text, ADD COLUMN fields jsonb NOT NULL DEFAULT '{}';
   CREATE UNIQUE INDEX users_email ON users (lower(email));
   -- Single-use links for resetting a password or confirming an email address.
   CREATE TABLE account_links (
       token_hash bytea PRIMARY KEY,
       user_id bigint NOT NULL REFERENCES users ON DELETE CASCADE,
       purpose text NOT NULL CHECK (purpose IN ('reset', 'verify')),
       expires_at timestamptz NOT NULL
   );
   CREATE INDEX account_links_user ON account_links (user_id);
   INSERT INTO config (name, data)
   VALUES ('accounts', '{"registration": "admins_only", "fields": []}')
   ON CONFLICT DO NOTHING;
   ```

4. **Account settings** are configuration named `accounts`:

   ```rust
   #[serde(rename_all = "snake_case")]
   pub enum Registration { AdminsOnly, Visitors, VisitorsWithApproval }
   pub struct AccountSettings { pub registration: Registration, pub fields: Vec<FieldDefinition> }
   ```

   It uses `FieldDefinition` from `entity`, and `auth` must not depend on `entity`, so put it in a
   new file `crates/entity/src/accounts.rs`, with `Content::account_settings()` and
   `Content::save_account_settings(original, changed)`. Profile field types are limited to
   `text`, `long_text`, `integer` and `boolean` for now: refuse others with a clear message.
   Add `accounts` to `is_known` in `transfer/src/snapshot.rs`.

5. **Validating profile fields.** In `entity/src/content_type.rs`, move the loop over
   `self.fields` inside `ContentType::validate_node` into a new public method
   `pub fn check_fields(&self, fields: &Fields, field_types: &PluginRegistry<dyn FieldType>) ->
   BTreeMap<String, String>` and call it from `validate_node`. Use it for profile fields with a
   `ContentType { id: "account", label: "Account", moderated: false, fields: settings.fields }`.
   Keep this change minimal: workstream B also edits this file.

6. **`auth` additions** (in `user.rs` unless noted):
   - `pub struct NewUser<'a> { name, email: Option<&'a str>, password, roles: &'a [RoleId], active: bool }`
     and `User::create_with(db, NewUser)`. Keep `User::create` working (it calls `create_with` with
     no email and `active: true`), because tests and `setup` use it.
   - Email check: trimmed, lower case for comparing, contains one `@` with text on both sides, no
     spaces, at most 254 characters. Taken emails give `Error::EmailTaken`; invalid ones
     `Error::InvalidEmail`.
   - Logging in accepts the name or the email address: `WHERE lower(name) = lower($1) OR
     lower(email) = lower($1)`.
   - `User::change_password(db, id, current, new, keep_session: &str)`: checks the current password,
     sets the new one, and deletes every other session of the user.
   - `User::set_email(db, id, email)`, `User::profile(db, id) -> (Option<String>, Fields-like
     serde_json::Value)` and `User::set_fields(db, id, &serde_json::Value)`. (`auth` cannot use
     `Fields` from `entity`; store and return `serde_json::Value`, and convert in `web`.)
   - New `account_link.rs`: `AccountLink::create(db, user, Purpose, lifetime) -> String` (a random
     token, stored as a hash, as for sessions) and `AccountLink::redeem(db, token, Purpose) ->
     Option<UserId>`, which deletes the link (single use) and ignores expired ones. Reset links last
     1 hour, verification links 24 hours.
   - `User::reset_password(db, id, new)`: sets the password, deletes all sessions and all reset
     links of the user.
   - Requests for reset emails are limited with the existing login limit:
     `login_limit::start(db, &format!("reset:{email}"), address)`. Never clear it on success.

7. **Pages** (`crates/web/src/`; add `accounts.rs` for the new handlers):

   | Route | What it does |
   |---|---|
   | `GET/POST /user/register` | Name, email, password. 404 when registration is `admins_only`. Creates the user with `active: false` and sends a verification link. |
   | `GET /user/verify/{token}` | Redeems the link. With `visitors`, activates the account; with `visitors_with_approval`, marks it as waiting (leave `active` false) and says an administrator will approve it. Shows a page saying what happened. |
   | `GET/POST /user/password` | Asks for an email address. Always shows the same message ("If an account uses this address, we sent a link to it."), whether or not the address exists. Sends the reset link only if the account exists and is active. |
   | `GET/POST /user/reset/{token}` | Shows a form for a new password; on post, redeems the link, sets the password and redirects to the login page with a message. An expired or used link shows a message and a link to `/user/password`. |
   | `POST /user/account/password` | Current and new password. On success, other sessions end. Sends a "your password was changed" email if the user has an email address. |
   | `POST /user/account/profile` | Email address and profile fields. |
   | `GET/POST /admin/people/settings` | Registration mode and the profile fields (reuse `TypeForm.svelte` if it fits; otherwise a small form for the field list). Needs `ADMINISTER_USERS`. |

   On `/admin/people`, show each person's email address, allow setting it when creating a user and
   on the existing update route, and show accounts waiting for approval at the top with an "Approve"
   button (which sets `active`). Add "Forgot your password?" and (when registration is open)
   "Create an account" links to `Login.svelte`. Pages under `/user/` other than `account` look like
   public pages (blocks are built for them); keep it that way.

8. **`App` and `main.rs`:** `App` gets a `Mailer` and the site URL (add a builder method like
   `with_renderer`, such as `App::with_mail(mailer, site_url)`, and default to the `Log` transport
   so existing tests keep working). Tests use `Mailer::memory()`.

**Checklist**

- [ ] `crates/mail` with SMTP, log and memory transports, and unit tests for building messages.
- [ ] Migration, account settings, profile fields validated with `check_fields`, transfer support.
- [ ] Registration in all three modes, email verification, approval.
- [ ] Password reset by email, single-use and expiring, without revealing which addresses exist.
- [ ] Password change that ends other sessions; email change; profile fields on the account page.
- [ ] Log in with name or email.
- [ ] Admin: email addresses, approving accounts, account settings page.
- [ ] `.env.example` and `README.md` explain `SITE_URL`, `SMTP_URL` and `MAIL_FROM`.

**Required tests** (most in `crates/web/tests/http.rs`, using `Mailer::memory()` and reading links
from the outbox): the full reset flow; a reset link works once and expires; a reset request for an
unknown address gives exactly the same response as for a known one and sends nothing; reset
requests are limited; registration is 404 when closed; registration with and without approval,
including that an unverified account cannot log in; changing the password requires the current one
and ends other sessions; logging in with an email address; a duplicate email is refused; links in
email use `SITE_URL` even when the request has another `Host` header; only people with
`ADMINISTER_USERS` can change account settings or approve accounts.

**Out of scope:** HTML email, a mail queue (sending happens during the request for now; workstream
D's jobs can take it over later), two-factor login, user pictures.

### B. Field types

**Goal:** content types can have date, date and time, link, list (choose from options), email
address, decimal number and content reference fields, and they work everywhere fields work: forms,
pages, views filters, the API and history.

**Design**

1. **`core/src/field.rs`.** Add variants to `FieldValue` (serde names in brackets):

   ```rust
   Date(String),          // "date": "2026-12-04"
   DateTime(String),      // "date_time": "2026-12-04T10:30:00Z", always UTC
   Link(LinkValue),       // "link": {"url": "https://…", "title": "Docs"}
   ```

   `pub struct LinkValue { pub url: String, pub title: String }`. List and email values stay
   `Text`; decimal numbers use the existing `Float`; content references use `Ref`. Add the `time`
   crate (`version = "0.3", features = ["parsing", "formatting", "macros"]`) to check that dates are
   real dates (no 2026-02-30). Dates are stored exactly in the formats above, so they sort as text.
   Add `pub fn is_safe_url(url: &str) -> bool` to `core` (move the logic from the private
   `is_safe_url` in `layout/src/link.rs` and make `layout` use the shared one) and use it for links.

2. **`entity/src/field_types.rs`.** Add field types (id, label, widget, formatter, accepted value):

   | id | Label | Widget | Formatter | Accepts |
   |---|---|---|---|---|
   | `date` | Date | `DateInput` | `Date` | `Date` |
   | `date_time` | Date and time | `DateTimeInput` | `DateTime` | `DateTime` |
   | `link` | Link | `LinkInput` | `Link` | `Link` with a safe URL |
   | `list` | List of options | `Select` | `ListLabel` | `Text` |
   | `email` | Email address | `EmailInput` | `Email` | `Text` that looks like an email address |
   | `decimal` | Decimal number | `DecimalInput` | `Number` | `Float` or `Int` |
   | `content` | Content reference | `ContentSelect` | `ContentLinks` | `Ref` |

3. **`entity/src/content_type.rs`.** `FieldDefinition` gets two settings, both
   `#[serde(default, skip_serializing_if = "Vec::is_empty")]` so stored types do not change:
   `options: Vec<ListOption>` for lists (`ListOption { key: String, label: String }`; keys are
   machine names, unique, at least one option) and `content_types: Vec<String>` for content
   references (empty means any type; each must exist). Check them in `ContentType::check` (which
   needs the list of content types: add a `types: &[ContentType]` argument and update its callers,
   including `transfer/src/import.rs`). A list value must be one of the keys; check that in
   `validate_node`, and drop values with keys that no longer exist in `Content::fit`, the same way
   removed terms are dropped.

4. **Content references** (`entity/src/references.rs`): `References` gets `nodes: Vec<(EntityId,
   String)>` (id and content type) for `Ref` values in `content` fields. `allow` checks that the
   node exists and has one of the allowed types. `index_references` records them in `entity_ref`:
   the `kind` passed to the SQL is the entity type, which is `node` for `content` fields (today it
   is the field type, which happens to equal the entity type for `term` and `media`). A node cannot
   refer to itself.

5. **Showing values** (`web/src/node.rs`, `field_props`): give each value what its formatter needs.
   Dates are formatted in the browser (add helpers to `frontend/src/lib/date.ts`, always UTC for
   `date`, the viewer's time zone for `date_time`, rendered as `<time datetime>`). List values show
   the option's label. Email addresses link with `mailto:`. Content references show the titles of
   referenced content as links, **only for content the visitor may view**, and add `node:<id>`
   cache tags for them.

6. **Forms** (`frontend/src/lib/FieldInput.svelte`, `fields.ts`, `types.ts`): one input per widget.
   `ContentSelect` reuses `ContentPicker.svelte`. `form_props` in `node.rs` sends list options and
   the titles of referenced content. `TypeForm.svelte` lets people edit list options (key and label
   rows) and choose content types for content references.

7. **Views** (`crates/views/src/view.rs` and `query.rs`): allow `Equals` for `list`, `email` and
   `date`; `AtLeast`/`AtMost` for `date`, `date_time` and `decimal`; sorting by `date`, `date_time`,
   `decimal` and `list`. The `value` of `AtLeast`/`AtMost` is an `i64` today. Make it an untagged
   enum `Bound { Int(i64), Float(f64), Text(String) }` so saved views keep working, and compare it
   with `to_jsonb(...)` as now; Postgres compares JSON numbers as numbers and strings as text, which
   is right for ISO dates. Update `frontend/src/lib/views.ts` with the new filter kinds.

8. **API** (`crates/api/src/content.rs` `plain`, `write.rs` `parse`, `openapi.rs` `field_schema`):
   dates are strings with `format: date` or `date-time`; links are objects `{url, title}`; lists are
   strings with `enum` of the keys; email addresses are strings with `format: email`; decimals are
   numbers; content references are UUID strings, like terms. Keep `site.check` passing for responses
   that use every new type.

**Checklist**

- [ ] The seven field types, with validation, forms, display and history.
- [ ] List options and content type restrictions editable on content types, checked on import.
- [ ] Content references indexed, access-checked when shown, and cache-tagged.
- [ ] Views filters and sorting for the new types, with old saved views still loading.
- [ ] API read and write for every new type, matching the OpenAPI document.

**Required tests:** `FieldValue` JSON round trip for each new variant; each field type accepts good
and refuses bad values (including 2026-02-30, `javascript:` links, unknown list keys, a reference to
a node of a type that is not allowed, and a node referring to itself); removing a list option drops
those values; a view filters by a date range and by a list value; a saved view with an integer
`AtLeast` still loads; content references to unpublished content are not shown to visitors; API
round trip (read, send back unchanged, nothing changes) for a type with every new field; an HTTP
test that creates content with every new field type through the form route.

**Out of scope:** date ranges, time zones per field, multiple values in one list field showing as
checkboxes (multiple-value lists may use repeated selects, as terms do).

### C. Image styles and focal points

**Goal:** site builders define image styles (sizes and crops). Editors set a focal point on each
image, and crops keep it in view. Media fields choose a style.

**Design**

1. **Migration `0015_image_styles.sql`:** add `focal_x real NOT NULL DEFAULT 0.5` and `focal_y real
   NOT NULL DEFAULT 0.5` to `media_file`, with `CHECK` constraints for 0 to 1. Insert four default
   styles into `config` (`ON CONFLICT DO NOTHING`): `thumbnail` (150 × 150, crop), `medium` (400
   wide), `large` (800 wide), `wide` (1600 wide).

2. **`ImageStyle`** in `crates/media/src/style.rs`, stored as configuration `image_style.<id>`:
   `{ id, label, width: u32, height: Option<u32>, crop: bool }`. Width and height from 16 to 4000;
   `crop` needs a height. Without `crop`, the image is scaled to fit the width (and height, if
   given) without changing its shape. Images are never made larger than the original. Add
   `image_style.` to `is_known` in `transfer/src/snapshot.rs`.

3. **Generating images.** Refactor `media/src/image.rs` so decoding (with the limits, orientation
   and colour profile it applies now) is a function both `make_copies` and styles use. A cropped
   style takes the largest area with the style's shape that keeps the focal point as close to its
   centre as the image allows, then resizes it. Write the crop rectangle calculation as a pure
   function and unit-test it, including focal points at the edges and images smaller than the
   style.

4. **Links and storage.** The link to a styled image is
   `/files/styles/<style>/<key>-<version>.<ext>`, where `version` is the first 8 hexadecimal
   characters of the SHA-256 of the style's JSON and the focal point. When either changes, the link
   changes, so files can be cached forever, as today. Add `Media::style_url(&self, style:
   &ImageStyle) -> Option<String>` (`None` for documents). The route
   `GET /files/styles/{style}/{name}` (in `web/src/media.rs`, next to `file`) parses the name, looks
   up the image by its key, and answers 404 unless the version matches the current one. That way
   only the current versions of existing styles can ever be generated. If the file is already in
   the store at `styles/<style>/<name>`, it is served; otherwise it is generated from
   `originals/<key>` (under the existing resizing semaphore), stored, and served with the same
   headers as `media::file`. Deleting an image also deletes its styled files
   (`ObjectStore::list` with the prefix `styles/`, matching the key).

5. **Focal point.** `MediaLibrary::set_focal_point(media, x, y)` (invalidates `media:<id>`). On
   `AdminMediaItem.svelte`, clicking the image sets the point (show a marker), and the page shows
   the thumbnail style as a preview.

6. **Using styles.** `FieldDefinition` gets `#[serde(default, skip_serializing_if =
   "Option::is_none")] image_style: Option<String>` for `media` fields (checked in
   `ContentType::check` against the styles that exist; pass the style IDs in, as with
   vocabularies). The media formatter uses the style's URL when set, and the responsive copies
   otherwise. `TypeForm.svelte` offers the choice for media fields. Workstream B also edits
   `FieldDefinition` and `TypeForm.svelte`; keep your changes there small.

7. **Admin page** `GET/POST /admin/media/styles` (list, add, edit, delete) with a new permission
   `administer image styles` (restricted). A style that a media field uses cannot be deleted; say
   which content types use it.

8. **API:** the `Media` representation in `crates/api/src/library.rs` gains `styles: {<id>: url}`
   for images (an empty object for documents). Update the `Media` schema in `openapi.rs`.

**Checklist**

- [ ] Migration, styles stored as configuration, with transfer support.
- [ ] Cropping around the focal point, generated once and served from the store.
- [ ] Links change when the style or focal point changes; old versions give 404.
- [ ] Focal point editing, admin page for styles, style choice on media fields.
- [ ] Styled files deleted with their image. API shows style links.

**Required tests:** crop rectangle unit tests; a styled image has the style's exact size; the second
request does not generate again (check the store); moving the focal point changes the link and the
old link gives 404; an unknown style or a document gives 404; deleting an image removes its styled
files; a style in use cannot be deleted; style validation; only people with the permission can
manage styles.

**Out of scope:** manual crop rectangles, WebP or AVIF output, styles for images inside formatted
text (they keep their responsive copies).

### D. Jobs, logs and status

**Goal:** the site runs background jobs and scheduled tasks, keeps a log that administrators can
read, and has a status page that says whether everything is working.

**Design**

1. **New crate `crates/system`** (`rustpal-system`), depending on `core`, `auth`, `sqlx`, `tokio`,
   `tracing`, `tracing-subscriber`, `serde`, `serde_json`, `async-trait`, `thiserror`.

2. **Migration `0016_system.sql`:**

   ```sql
   CREATE TABLE jobs (
       id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
       kind text NOT NULL,
       payload jsonb NOT NULL,
       run_at timestamptz NOT NULL DEFAULT now(),
       attempts integer NOT NULL DEFAULT 0,
       max_attempts integer NOT NULL DEFAULT 5,
       locked_until timestamptz,
       last_error text,
       created_at timestamptz NOT NULL DEFAULT now()
   );
   CREATE INDEX jobs_due ON jobs (run_at) WHERE attempts < max_attempts;
   CREATE TABLE scheduled_tasks (name text PRIMARY KEY, last_run_at timestamptz, last_error text);
   CREATE TABLE log_entries (
       id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
       at timestamptz NOT NULL DEFAULT now(),
       level text NOT NULL,
       target text NOT NULL,
       message text NOT NULL,
       fields jsonb NOT NULL DEFAULT '{}'
   );
   CREATE INDEX log_entries_at ON log_entries (at DESC);
   ```

3. **Jobs.** `Jobs::enqueue(db: &mut PgConnection, kind, payload: &impl Serialize, run_at:
   Option<...>)`, so a job can be added in the same transaction as the change that needs it. A
   `JobHandler` trait (`Plugin` plus `async fn run(&self, payload: serde_json::Value) ->
   Result<(), JobError>`, where `JobError` is a `thiserror` enum), registered in a `PluginRegistry` by kind. The runner claims
   due jobs with `FOR UPDATE SKIP LOCKED` (set `locked_until` 5 minutes ahead and increase
   `attempts`), so several servers can run it at once. On success the job is deleted. On failure,
   `last_error` is set and `run_at` moves back by 30 seconds × 2^attempts. A job that has used all
   its attempts stays in the table as failed.

4. **Scheduled tasks.** A `ScheduledTask` trait (`name`, `every: Duration`, `async fn run`). The
   runner claims a due task with one `UPDATE scheduled_tasks SET last_run_at = now() WHERE name = $1
   AND (last_run_at IS NULL OR last_run_at < now() - $2) RETURNING name` (insert the row first if it
   is missing), so only one server runs it. Built-in tasks: delete expired sessions, login attempts
   older than an hour, expired API tokens more than 30 days old, and log entries older than 30
   days.

5. **The runner** is `System::run(self)`, a loop that checks every 2 seconds, started from
   `serve()` in `crates/web/src/main.rs` with `tokio::spawn`. It must stop cleanly when the server
   stops (pass a shutdown signal) and never stop because one job fails.

6. **The log.** A `tracing_subscriber::Layer` that sends `WARN` and `ERROR` events, and `INFO`
   events whose target is `audit`, through a bounded `tokio::sync::mpsc` channel (10,000 entries;
   if it is full, count the dropped entries and log the count later) to a task that writes them in
   batches. It must never block or slow down requests. Wire it into `main.rs` next to the existing
   stdout logging; the database is connected after logging starts, so use
   `tracing_subscriber::reload` or start the database layer once the pool exists.

7. **Audit events.** Add `tracing::info!(target: "audit", ...)` with the user and the thing affected
   for: logins (success, wrong password, too many attempts), role and permission changes, users
   created, blocked or deleted, content deleted, and configuration imported. Keep each to one line
   where the event happens; do not restructure those handlers.

8. **Pages** (permission `view site reports`, restricted):
   - `GET /admin/reports/logs`: newest first, 50 per page, filter by level, search the message.
   - `GET /admin/reports/status`: a list of checks, each with a status (fine, warning or problem)
     and a sentence. Checks: database reachable and its version; the latest migration; jobs waiting
     and jobs failed (with "Retry" and "Delete" buttons for failed jobs); each scheduled task's last
     run and error; uploads folder writable (write and delete a small file through the object
     store); server-side rendering reachable, if configured; secure cookies on; proxy setting.
     Make checks a `StatusCheck` trait in `system`, so other workstreams can add their own later.

**Checklist**

- [ ] Crate, migration, jobs with retries and backoff, scheduled tasks, runner started by `serve`.
- [ ] Database log layer that never blocks; audit events; pruning.
- [ ] Logs page and status page with the checks above; retry and delete for failed jobs.

**Required tests:** a job runs once; a failing job is retried later and ends up failed after its
attempts; two runners at the same time never run the same job twice (run them concurrently in a
test); a scheduled task runs once across two runners and again after its interval; the log layer
stores warnings and audit events but not other `info` events; pruning; both pages need the
permission.

**Out of scope:** a cron syntax, a separate worker process, email alerts.

### E. Views displays and relationships

**Starts after B is merged.** It uses B's field types and content reference fields.

**Goal:** views can show results as a table or a list of chosen fields, group them, and show fields
of referenced content.

**Design**

1. `View` (in `crates/views/src/view.rs`) gets, both with `#[serde(default)]` so saved views keep
   working:

   ```rust
   pub enum Display { Teasers, List { columns: Vec<Column> }, Table { columns: Vec<Column> } } // default Teasers
   pub enum Column {
       Title, Created, Updated, Type,
       Field { name: String },
       /// A field of content that a content reference field (workstream B) refers to.
       Referenced { via: String, field: String },  // field may be "title"
   }
   pub group_by: Option<Column>,
   ```

2. Checks (`View::errors`): columns and `group_by` refer to fields of the view's content type (a
   content type is required for `Field` and `Referenced` columns); `via` is a `content` field; for
   `Referenced`, `field` exists on at least one of the field's allowed content types (or on any type
   if it allows all).

3. **Running** (`query.rs`): keep the query as it is (it finds the node IDs). Then build rows: a new
   `Results.rows: Vec<Row>` where `Row { node: id, cells: Vec<Cell> }` and `Cell` is a small enum
   `Text(String) | Link { text, url } | Image { src, alt } | Date(String) | DateTime(String) |
   Empty`. Term references show their names, media shows a thumbnail (use the `thumbnail` image
   style if `Media::style_url` exists, which workstream C adds; otherwise `Media::thumbnail()`),
   content references show titles linking to the content. Load referenced nodes in one batch with
   `Content::load_many`, and only show what the visitor may view. Add cache tags for everything
   referenced. Grouping sorts nothing: it groups consecutive rows with the same value, so sort by
   the same field to get proper groups.

4. **Pages:** `View.svelte` shows teasers (as now), a list of rows, or a table (inside `.scroll`),
   with group headings. `AdminView.svelte` gets a display choice, a column editor (add, remove,
   move up, choose the field) and a group choice; the preview (`/admin/view-preview`) returns rows
   and shows the same display.

**Checklist:** display types; columns with all cell kinds; relationships through content
references; grouping; editor and preview; old views unchanged.

**Required tests:** each display type; a table with term, media, date and referenced columns;
referenced unpublished content is not shown to visitors; changing referenced content changes the
cached view page; an invalid column is refused with a clear error; a view saved before this change
still loads and shows teasers.

**Out of scope:** exposed filters, aggregation (counts, sums), relationships more than one level
deep.

### F. Custom workflows

**Goal:** site builders define their own moderation workflows (states and transitions), like
Drupal's Workflows module, instead of the four fixed states.

This changes code that many features rely on. Read `crates/entity/src/state.rs`,
`content.rs` (`save_with_note`, `save_as`, `latest`, `version_to_edit`), `access.rs`
(`impl State`), `crates/web/src/node.rs` (`next_states`, `change_state`, `form_props`), and
`crates/entity/tests/moderation.rs` before starting. All existing moderation tests must keep
passing, adapted only where names change.

**Design**

1. **Workflow** in `crates/entity/src/workflow.rs`, stored as configuration `workflow.<id>`:

   ```rust
   pub struct Workflow { pub id: String, pub label: String, pub states: Vec<WorkflowState>,
                         pub transitions: Vec<Transition>, pub initial: String }
   pub struct WorkflowState { pub id: String, pub label: String,
       /// Visitors can see a version in this state.
       pub published: bool,
       /// Saving a version in this state makes it the live version, even while another is published.
       pub live: bool }
   pub struct Transition { pub id: String, pub label: String, pub from: Vec<String>, pub to: String }
   ```

   Checks: machine-name IDs, unique; `initial` and every `from`/`to` are states; at least one state
   is `published`; every published state is also `live`.

2. **States become strings.** Replace the `State` enum with `pub struct State(String)`
   (`#[serde(transparent)]`, `sqlx::Type` as text) with constants or constructors for `draft` and
   `published`, which content types without a workflow use. Content types replace `moderated: bool`
   with `workflow: Option<String>`. Old stored content types and old export files still have
   `moderated`: deserialize them so `moderated: true` becomes `Some("editorial")` (use
   `#[serde(from = "...")]` with a private struct that has both fields).

3. **Migration `0017_workflows.sql`:**
   - Insert the `workflow.editorial` configuration, which behaves exactly like today: states
     `draft` (not published, not live), `review` (not published, not live), `published` (published,
     live), `archived` (not published, live); transitions `create_draft` (from all four to draft),
     `submit` (draft → review), `send_back` (review → draft), `publish` (draft, review, archived →
     published), `archive` (published → archived), `restore` (archived → draft).
   - Rewrite stored content types: `moderated: true` becomes `"workflow": "editorial"`, and remove
     `moderated` (`jsonb` operators in SQL).
   - `revision_translation.published` is generated from `state` today. Drop it and add a plain
     `published boolean NOT NULL` column, filled from the old rule (`state = 'published'`), because
     with custom states only the workflow knows. Drop the `CHECK` on `state`.
   - Permissions: today, anyone who can edit can save drafts and send content for review, and
     `publish content` and `archive content` allow the rest. Each transition gets the permission
     `use <workflow> transition <transition>`. Grant `use editorial transition create_draft`,
     `submit`, `send_back` and `restore` to every role that has any `create … content` or
     `edit … content` permission; replace `publish content` with `use editorial transition publish`
     and `archive content` with `use editorial transition archive` in `role_permissions`. Remove the
     old `PUBLISH` and `ARCHIVE` permissions from the code.

4. **Saving** (`content.rs`): `published` is written explicitly (from the workflow state, or `state
   == published` without a workflow). The rule for whether a draft waits beside the live version
   becomes: the type has a workflow, the current version is published, and the new state is not
   `live`. `create_entity` in `store.rs` writes `published = true`. Validate that the state exists in
   the type's workflow (or is `draft`/`published` without one).

5. **Who can do what** (`access.rs`, `node.rs`, `api/src/write.rs`): the states someone may give a
   version are the targets of transitions from its current state (or from `initial` for new
   content) whose permission they have; `bypass node access` allows all. Saving in the same state
   needs a transition from that state to itself (as with Drupal's `create_draft`). Replace
   `next_states` and the edit form's `states` list with this. Buttons use the transition labels.
   `save_as` enforces it, so the API follows automatically; update its error message and the
   OpenAPI `State` schema (a string; list the states of the type's workflow with `enum`).

6. **Pages:** `/admin/workflows` (list, add, edit, delete; permission `administer workflows`,
   restricted). A state or transition editor similar to the menu link editor. A workflow used by a
   content type cannot be deleted; a state that versions use cannot be removed (say how many). The
   content type form chooses a workflow instead of the checkbox. "Needs review" in the content list
   becomes a filter by state.

7. **Transfer:** add `workflow.` to `is_known`; old exported content types with `moderated` import
   correctly; `import.rs` validates workflows and content types against them.

**Checklist:** workflow type, storage and checks; migration with data and permission changes; saving
and access by transition; edit form, state buttons and content list; workflow admin pages; API and
transfer.

**Required tests:** all existing moderation tests pass; a custom workflow with an extra
`legal_review` state works end to end; a transition is refused without its permission; a state in
use cannot be removed; an old content type with `moderated: true` loads with the editorial
workflow; importing an old export works. Also add a test in `crates/db/tests` that inserts data in
the pre-migration shape into a database migrated up to `0016` and checks it after `0017` (use
`sqlx::migrate::Migrator` with only the migrations up to 16, then the full one).

**Out of scope:** transitions that send email, scheduled transitions.

### G. Themes and the module API

**Starts after all other workstreams are merged.**

**Goal:** sites can choose a look (theme) for public pages and for administration, and new features
can be added as Rust crates without editing lists in the existing crates.

Installing modules while the site runs is not a goal. Modules are crates compiled into the
`rustpal` program; that is a deliberate design choice.

**Design: themes**

1. A theme is a folder `frontend/src/themes/<id>/` with `theme.css` (CSS variables only, scoped to
   `:root[data-theme="<id>"]`, overriding the ones in `app.css`) and optionally `Layout.svelte` (to
   replace `lib/Layout.svelte` for public pages). `frontend/src/themes/index.ts` lists the themes
   (id, label, optional layout component), loaded eagerly like pages.
2. Move today's look into the `default` theme without changing how it looks. Add a second theme,
   `fjord` (serif headings, a centred single column, a different accent colour, the menu under the
   site name), to prove themes work.
3. `Site` (`crates/layout/src/site.rs`) gets `theme: String` and `admin_theme: String`, both
   defaulting to `"default"` with `#[serde(default = ...)]`, chosen on `/admin/site`. The visitor's
   page data includes the theme to use (public pages: `theme`, administration pages: `admin_theme`).
   The `<html>` element gets `data-theme` on the server, so server-side rendering and the first paint
   use the right theme (set it in `visitor.rs` `document()`).

**Design: module API**

1. New crate `crates/extend` (`rustpal-extend`) with:

   ```rust
   pub trait Module: Send + Sync {
       fn id(&self) -> &str;
       fn label(&self) -> &str;
       fn permissions(&self, site: &SiteDefinition) -> Vec<Permission> { vec![] }
       fn field_types(&self) -> Vec<Arc<dyn FieldType>> { vec![] }
       fn block_types(&self) -> Vec<Arc<dyn BlockType>> { vec![] }
       fn admin_links(&self) -> Vec<AdminLink> { vec![] }   // label, url, permission needed
       fn status_checks(&self) -> Vec<Arc<dyn StatusCheck>> { vec![] }
       fn scheduled_tasks(&self) -> Vec<Arc<dyn ScheduledTask>> { vec![] }
   }
   pub struct Modules(Vec<Arc<dyn Module>>);   // with methods that collect each of the above
   ```

   `SiteDefinition` holds what permissions depend on (content types, vocabularies, workflows).
2. Each existing crate exposes a module (`rustpal_entity::module()`, `rustpal_views::module()` and
   so on). `web` builds `Modules` in one place. Replace the hard-coded lists with it:
   `transfer::defined_permissions`, the field types in `Content::new`, the block types in
   `Layout::new`, the status checks and scheduled tasks from workstream D, and the admin links.
3. **Admin links** come from the server: the visitor's `user` props get
   `adminLinks: [{ label, url }]` (only links whose permission the visitor has), and `Layout.svelte`
   shows them instead of its hard-coded list and the `canManage…` flags (remove those flags).
4. Add `crates/extend/tests` with a small test module that adds a permission, a field type, a block
   type and an admin link, and checks that each appears on the site.

**Checklist:** themes folder, two themes, theme settings, server-side `data-theme`; module trait,
every crate as a module, hard-coded lists replaced, admin links from modules; README section "Adding
a module".

**Required tests:** the theme setting reaches the page data and the HTML; the test module's
permission, field type, block type and admin link all appear; admin links respect permissions; all
existing tests still pass.

**Out of scope:** installing modules at runtime, themes outside the repository, a theme marketplace.

---

## 6. For the coordinator: merging

1. Merge finished branches into `main` one at a time with `git merge --no-ff`, in the order A, B,
   C, D (wave 1), then E, F, then G.
2. After each merge, resolve conflicts in shared files (routes, `Layout.svelte`, `visitor.rs`,
   `types.ts`, `TypeForm.svelte`, `content_type.rs`, `import.rs`), run `scripts/check.sh`, and run
   the browser test before merging the next branch.
3. After A and B are both merged, let profile fields use B's new field types (extend the allowed
   list in A's account settings).
4. After D is merged, consider moving A's email sending into a job.
5. Before F's migration reaches the owner's database, back it up and try the migration on a copy,
   as was done for `0012_moderation.sql`.
6. Remove each worker's Postgres container once its branch is merged:
   `docker rm -f rustpal-pg-<name>`.
