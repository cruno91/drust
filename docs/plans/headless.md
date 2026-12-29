# Plan: headless API, content events and webhooks (workstream H)

Follows `drupal-gaps.md` sections 2.2 and 2.3. Migration `0024_webhooks.sql`. Differences from
that design are marked **Changed**.

## Build order (three parts, each merged into this branch in small commits)

1. **Events and subscribers** (no changes to `views`).
2. **Webhooks.**
3. **The query API.** Needs S merged first. I will ask the coordinator to merge `followups` into my
   branch before I touch `crates/views/src/query.rs`.

## 1. Content events (for W and U to use)

`crates/core/src/content_event.rs`, exported from `rustpal_core`, so subscribers need no
dependency on `entity`:

```rust
pub enum ContentEventKind { Created, Updated, Published, Unpublished, Deleted }  // serde snake_case
pub struct ContentEvent {
    pub kind: ContentEventKind,
    pub entity: EntityId,
    pub uuid: String,              // core has no uuid crate; the API already uses strings
    pub content_type: String,
    pub revision: Option<i64>,     // None for Deleted
    pub live: bool,                // false: a draft saved beside the live version
    pub actor: Option<UserId-as-i64>,  // see note
    pub at: String,                // RFC 3339 UTC
}
impl ContentEventKind { pub fn name(&self) -> &'static str }  // "content.published" ...

#[async_trait]
pub trait ContentSubscriber: Plugin {      // Plugin::id() names the subscriber
    fn wants(&self, event: &ContentEvent) -> bool;
    async fn handle(&self, event: &ContentEvent) -> Result<(), SubscriberError>;  // Err is retried
}
pub struct SubscriberError(pub String);
```

- `actor` is `Option<i64>`: `UserId` lives in `auth`, which `core` cannot use.
- **Changed:** `handle` has no `db` argument. Modules already keep their own pool (as `System(db)`
  does), and `core` cannot name `PgPool`. The error is a core type, not `JobError`, because `core`
  cannot depend on `system`.
- **Kind:** from the published flag before and after the save. New node is `Created`. Saved while
  not published before and after is `Updated`. Not published to published is `Published`. Published
  to not published (the live version changes to an unpublished state) is `Unpublished`. A draft
  waiting beside a live version is `Updated` with `live: false`. A new node that is published at
  once emits `Created` only; receivers read `live` and the API for the state. Delete is `Deleted`.
- **Outbox:** `Content::store` and `Content::delete` call
  `rustpal_system::enqueue(&mut tx, "content.event", &event, None)` just before `tx.commit()`.
  `entity` gains a dependency on `system` (`system` depends on `core`, `auth`, `db` only, so no
  cycle). One call at the end of each; both are additive. The actor for `store` is `author`; for
  `delete` there is no argument today, so I add `Content::delete_as(node, actor)` and keep `delete`
  calling it with `None`.
- **Fan-out** lives in `extend`. `Module` gets
  `fn content_subscribers(&self) -> Vec<Arc<dyn ContentSubscriber>>` (default empty). `Modules`
  adds one built-in job handler `content.event`, which loads the subscribers, and for each one that
  `wants` the event enqueues `content.event:<subscriber id>` in one transaction. `Modules::job_handlers`
  also returns one handler per subscriber, with kind `content.event:<id>`, that calls `handle`.
  A failing subscriber retries on its own and never blocks another.
- **How W and U use it:** implement `ContentSubscriber` in a module and return it from
  `content_subscribers`. Nothing else is needed. To emit events from new code paths, they save
  through `Content`, which emits.

## 2. Webhooks

- **New crate `crates/webhooks`** (`rustpal-webhooks`): depends on `core`, `system`, `reqwest`
  (rustls, no redirects), `hmac`, `sha2`, `aes-gcm`, `base64`, `sqlx`. It is a crate of its own
  because HTTP and crypto do not belong in `system`. It is below `extend` in the chain; the module
  and its admin pages are in `crates/extend/src/webhooks.rs` (routes use the module-routes API),
  registered in `built_in.rs`.
- **Migration `0024_webhooks.sql`:** tables `webhook` and `webhook_delivery` as in the research
  design, except `secret bytea NOT NULL` holds `nonce(12) || AES-256-GCM ciphertext`. It is a table,
  not configuration, so `transfer` never sees it (a test checks an export holds no webhook).
- **Secret and key.** `SECRET_KEY` is 32 random bytes in base64 (`openssl rand -base64 32`); the
  README says so. `SecretKey::from_env()` returns `Missing` or an error for a wrong length or bad
  base64; the site still starts (only webhooks are off). **Without a key:** the subscriber's `wants`
  is false, the webhook pages show "Webhooks are off. Set SECRET_KEY to turn them on." and refuse to
  add or change webhooks, and the status page shows a Problem line saying the same.
  The secret is 32 random bytes shown as `whsec_<base64>` exactly once, on the page that makes the
  webhook (and again on "Make a new secret"). It is never in a list or edit page, the log, a job
  payload or an error. The deliver job carries only `{webhook, event}`, and the secret is decrypted
  while sending. The associated data of the encryption is the constant `rustpal webhook v1`.
- **Delivery** is the `ContentSubscriber` of the module: `handle` enqueues one `webhook.deliver`
  job per active matching webhook (filters: event kinds `events`, optional `content_types`). The
  `webhook.deliver` handler (`JobHandler`) sends
  `{"type":"content.published","id","content_type","revision","url","at"}` (no field values),
  with Standard Webhooks headers `webhook-id` (the job event id), `webhook-timestamp` and
  `webhook-signature: v1,<base64 HMAC-SHA256 of "id.timestamp.body">`. Timeout 10 s, response read
  to 1 KB. Any non-2xx or error is recorded in `webhook_delivery` and returned as `JobError`, so the
  queue retries with backoff. A scheduled task keeps the last 100 deliveries per webhook.
- **Addresses.** `https` only. The host is resolved by us (`tokio::net::lookup_host`); every
  address must pass `is_public` (refuses loopback, private, link-local, CGNAT 100.64/10, unspecified,
  multicast, documentation, `fc00::/7`, `fe80::/10`, IPv4-mapped IPv6 of those, and the metadata
  address). The client then connects to the checked address with `ClientBuilder::resolve`. The same
  check runs when an administrator saves a URL (for a quick message) and again on each delivery.
  **Changed (stricter):** redirects are never followed (`Policy::none()`), so a 3xx is a failed
  delivery. This is the safest reading of "check on redirects". `WEBHOOKS_ALLOW_PRIVATE=1` also
  allows `http` and private addresses, for development and the tests.
- **Pages** (module routes, `administer webhooks`, a restricted permission in `webhooks`):
  `GET /admin/config/webhooks` (list with last status), `GET/POST /admin/config/webhooks/new`,
  `GET/POST /admin/config/webhooks/{id}` (edit, recent deliveries), `POST .../{id}/secret` (new
  secret), `POST .../{id}/test` (sends a `webhook.test` event), `POST .../{id}/delete`. Svelte:
  `AdminWebhooks.svelte`, `AdminWebhook.svelte`. Link in the administration bar.
- **Status checks:** key missing, and warning when the last 5 deliveries of a webhook failed.

## 3. The query API

Typed parsing in `crates/api/src/query.rs` as designed: `filter[field][eq|gte|lte|contains]`,
`sort=-created,title`, `fields=`, `include=`, `page[offset]`; unknown or bad input is a 400
problem naming the parameter (e.g. `filter[x]`). Reuses `rustpal_views::Filter` and its
checks; `api` gains dependencies on `views` and `layout`.

- `Views::matching(&Selection) -> QueryBuilder` refactor of `push_matches` (after S); `Views::run`
  goes through it. The API list uses it for published content (`state=` for editors keeps the old
  query, the `id` cursor stays for the default sort, `page[offset]` up to 10,000 for other sorts).
- **include**: depth 2, at most 50 items, deduplicated, one batched load per depth, one function
  `can_view_node` used both by lists and includes. Unseen targets stay bare UUIDs. Terms and media
  need no per-item check beyond the existing library rules (terms need `access content`).
- **fields**: trims `fields` of each item; `id`, `type`, `url` always stay.
- **`GET /api/v1/route?path=`**: alias or node path, or a view path; the 404 for unknown and
  unviewable content is one shared function so the bodies are byte-identical. Redirect kind is
  left for U (documented hook: the function returns an enum `Route`).
- **`GET /menus/{id}`** (tree, links to unviewable content left out), **`/site`**,
  **`/views/{id}?page=`** (the view's own permission, results as content items).
- **ETag layer** for GETs without `Authorization`: strong `ETag` (SHA-256 of body, 16 bytes),
  304 for `If-None-Match`, `Cache-Control: public, max-age=0, s-maxage=60`, `Vary: Authorization`,
  `Cache-Tag` from tags the handler puts in a response extension. Token responses are `private`.
  Single-node responses keep their revision ETag (used for `If-Match` on PATCH).
- **OpenAPI:** every new parameter and path, new schemas; `site.check` covers all responses.

## Access and security (section 4.2)

Access is checked on the server for every route: the API with `Caller`, webhook pages through the
route `Access` before the handler runs, and POSTs go through the existing cross-site guard. Secrets:
encrypted, shown once, never logged. SSRF as above. A webhook body carries no field values, so
drafts never reach an endpoint. Unviewable content never appears in `include`, `route`, menus or
views.

## Tests (named as sentences)

- core/entity: a rolled-back save enqueues nothing; publishing a draft emits `Published`; a draft
  beside the live version emits `Updated` with `live: false`; delete emits `Deleted` with the UUID.
- extend: a test module receives the event; one failing subscriber does not stop another.
- webhooks: signature matches a fixed test vector; encryption round trip and a wrong key fails;
  `http://127.0.0.1` and a host resolving to 10.0.0.1 are refused (and every range in a table
  test); a 302 is not followed; a 500 is retried and recorded then ends as failed; the secret never
  appears in the export; no `SECRET_KEY` turns delivery off and the status page says so.
- web `http.rs`: webhook pages need `administer webhooks`; the secret appears once only.
- api: filter by date range and list value; 400 for unknown field; sort by title then created;
  `fields`; `include` once each; unpublished target is a UUID for anonymous and included for an
  editor; depth and count limits; route lookup for alias and view, byte-identical 404s; menus omit
  unpublished targets; `If-None-Match` gives 304; token responses are `private`; round trip of every
  field type still passes `site.check`.

## Shared files I will touch (small, additive)

`Cargo.toml` (workspace members, dependencies `hmac`, `aes-gcm`, `base64`), `crates/core/src/lib.rs`,
`crates/entity/src/content.rs` and its `Cargo.toml`, `crates/extend/src/{module,modules,built_in,lib}.rs`,
`crates/extend/Cargo.toml`, `crates/api/*`, `crates/views/src/{query,store}.rs`,
`crates/transfer/src/import.rs` (`defined_permissions` gets `administer webhooks`),
`crates/web/src/main.rs` (read `SECRET_KEY`), `frontend/src/lib/types.ts`, `README.md`,
`.env.example`, `.sqlx/`.

## Out of scope

GraphQL; webhook batching; per-webhook custom headers; field values in webhook bodies; webhooks for
non-node entities (terms, media); rotating `SECRET_KEY` (a changed key makes old secrets
unreadable: the page then says "Make a new secret"); CDN purge module; search filters (S).
