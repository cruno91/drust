# Plan: redirects, URL patterns, sitemap and meta tags (workstream U)

Migration `0029_redirects.sql`. Research: `drupal-gaps.md` 2.7. Where I differ from it is marked **Differs**.

## Checked against the code
- `path_alias` holds node aliases (`entity_id`, unique, so one alias per node) and view paths (`view`). So "is this path taken?" is one lookup, and views are already covered by it.
- Aliases are saved in `content.rs::set_alias`, only when the revision goes live (`waits` drafts only call `check_alias`). That is the one place where "the live alias changed" is known.
- `<title>` comes only from `Title.svelte` (`svelte:head`), so without SSR there is no title or any meta tag before JS runs. `document()` receives the whole page JSON in both modes, so the head can be written from it.
- `cache_pages` caches any anonymous GET whose response carries `CacheMetadata`, so an XML response can be cached with tags the same way as pages.
- `ReservedPaths` is `content.reserved_paths` (module routes and built-in routes). Content already refuses them as aliases.

## Tables and types (crate order kept)
**`0029_redirects.sql`**
```sql
CREATE TABLE redirect (
  source text PRIMARY KEY,                       -- normalised path: starts with /, no query, no trailing /
  target_entity bigint REFERENCES entity ON DELETE CASCADE,
  target_path text,                              -- same-site path, or an absolute https URL
  status smallint NOT NULL DEFAULT 301 CHECK (status IN (301, 302, 307, 308)),
  automatic boolean NOT NULL DEFAULT false,      -- made by a path change; shown as such in the list
  created_by bigint REFERENCES users ON DELETE SET NULL,
  created_at timestamptz NOT NULL DEFAULT now(),
  CHECK ((target_entity IS NULL) <> (target_path IS NULL))
);
CREATE INDEX ON redirect (target_entity);
CREATE INDEX ON redirect (target_path);
```
**`entity`** (new `redirect.rs`, `path_pattern.rs`, `seo.rs`; edits in `content.rs`, `content_type.rs`):
- `Redirect`, `Content::redirect_at(path)`, `list/create/delete`, permission `administer redirects`
  (added to `defined_permissions` in transfer). External targets need the same permission; a separate
  permission would add nothing, since only administrators can reach this form at all. They must be `https://`.
- Rules, in one function `check_redirect(source, target)` used by the form and tested alone:
  source is normalised; source is not in `ReservedPaths`, not in `path_alias` (content or a view), and
  not already a source; a path target must pass `is_safe_url` and be same-site; **no chains**: the
  target may not be the source of another redirect, and the source may not be the target of another
  one; **no loops**: target equal to the source is refused. A target that is a node alias is stored as
  `target_entity` (resolved when served), so later alias changes never break it.
- In the save transaction, when the live alias changes from `A` to `B` (`set_alias`): insert
  `A → entity` (automatic), delete any redirect whose source is `B`, and turn redirects that have
  `target_path = A` into `target_entity` redirects (keeps chains from forming). Removing the alias
  (alias set to none) also leaves `A → entity`, which then lands on `/node/{id}`. Deleting the node
  removes its redirects through the cascade. Cache tag `redirects` is invalidated.
- `ContentType` gains `path_pattern: Option<String>` and `seo: SeoMapping { description_field, image_field,
  in_sitemap: bool (default true) }`, all `serde(default, skip_serializing_if)` so old exports and
  stored types read unchanged (`StoredContentType` must copy them across). `check()` parses the pattern
  and refuses unknown tokens and unknown or wrong-kind fields.
- `PathPattern` is parsed once into `Vec<PatternPart>`, never evaluated as a template. Tokens:
  `[title] [type] [id-free: not available before first save] [year] [month] [day]` (from created time)
  and `[field:<name>]` for text, list and date fields. **Differs**: no `[term]` token this round
  (needs a term lookup per node and an order for several terms); say so in the report. Slugs: new
  dependency `deunicode`, lower case, hyphens, 100 characters per part, `Content::unique_alias`
  adds `-2`, `-3` against `path_alias`, redirect sources and `ReservedPaths`. A pattern that
  produces an empty part drops it; an empty result gives no alias.
- `MetaValue { title, description, noindex }` as `FieldValue::Meta` in `core`, with built-in field type
  `meta` (one per content type, validated for length: 70 and 200). **Differs**: the doc put it in
  core too; I add match arms in `api/content.rs`, `api/write.rs` and `views/rows.rs` (one line each)
  because those matches are exhaustive. The alternative, a JSON blob in a `Text` value, hides the
  type, so I do not use it.
- `seo.rs`: `Head::for_node(node, content_type, site, image_url) -> Head`, a pure function that builds
  title, description (override, else the mapped field as plain text cut at 160), canonical
  (`SITE_URL` + `node.url()`), `og:title/description/url/type/site_name/image`, `twitter:card`, and
  `robots noindex`. It lives in `entity` so the API can reuse it for `meta` later.

## Web (`crates/web`)
- **Serving** in `node::show_alias`: alias, then view, then `redirect_at(path)`, then 404. Module and
  built-in routes win because they never reach the fallback. Answer: `Redirect` with the stored
  status; entity targets resolve to the node's current `url()`; query string is dropped. A redirect
  whose entity has no readable URL is ignored. External targets are written only as stored
  (administrator-entered, https). One indexed query on the 404 path only.
- **Admin** `/admin/config/redirects` (list with paging by 50, add, delete) and `AdminRedirects.svelte`,
  link in the admin menu. Server checks `administer redirects` on every route and change.
- **Node form**: the alias field gets a "Generate automatically" checkbox (`auto_alias`). Server side it
  is on for new nodes of a type with a pattern, and for existing ones when the saved alias equals what
  the pattern gives for the saved version, so no new column. When on, `NodeForm::apply` ignores the typed
  alias and the server generates it. The node form also gets the `meta` widget (`MetaWidget.svelte`)
  for types that have the field.
- **Type form** (`TypeForm.svelte`, `types.ts`): path pattern, "in sitemap", description and image
  field choices, and a "Update existing paths" button (`POST /admin/types/{id}/paths`, permission
  `administer content types`). It enqueues job `regenerate_paths {type, only_missing}`; the job works in
  batches of 100 nodes, regenerates through the normal save path (so redirects are made and the alias
  rules apply) and invalidates tags. The page says how many were queued.
- **Sitemap**: `GET /sitemap.xml` and `GET /sitemap-{n}.xml`, `GET /robots.txt`, registered in `lib.rs` so
  they are reserved. Visibility is computed for the **anonymous** account, never the requester's:
  `access content` plus the node being published; types are filtered in SQL by the list of types, and
  nodes with `noindex` or types with `in_sitemap = false` are left out. `lastmod` is the current
  revision time. Page size 50,000 (`App::sitemap_page_size` so a test can use 2): up to that size
  `/sitemap.xml` is a `urlset`; above it, a `sitemapindex` pointing to `/sitemap-1.xml` and so on.
  All `loc` values are `SITE_URL` + path, XML-escaped. Responses carry `CacheMetadata` with tags
  `node_list`, `roles` and `site`, so `cache_pages` stores them and any content or permission change
  drops them. `robots.txt` disallows `/admin/`, `/user/`, `/api/` and `/node/add`, and names the sitemap.
- **Head**: `Visitor` gets `head: Option<Arc<Head>>`; `show_node` sets it (like it sets `content_type`);
  `respond` writes it to `page["head"]`; `document()` writes `<title>`, `description`, `canonical`, `og:*`,
  `twitter:card`, `robots` from it, all through `escape`. With SSR, `document()` removes the `<title>`
  that the render server returned, so there is one. After navigation in the browser a small effect in
  `Layout.svelte` updates the same tags from `page.head`. Pages without `head` (admin, views) keep
  today's behaviour.

## Access and security (4.2)
- Every redirect page and the regenerate action check permissions on the server; the sitemap uses
  anonymous permissions only, so restricted and unpublished content never appears, and a logged-in
  requester gets the same file.
- Links come from `SITE_URL`, never `Host`. Redirect targets never come from the request. External
  targets: admin-only, https, shown in the list.
- Head and XML values are escaped; test with `"><script>` in title and meta fields.
- Redirect lookup uses bound parameters only. Sources are normalised, which also stops `//host`
  sources and targets.

## Tests (named as sentences)
- entity: changed alias leaves a 301 source; A→B→C sends `A` straight to the node; a new alias equal
  to a redirect source removes it; deleting the node removes its redirects; a draft that waits makes
  none; `check_redirect` refuses a loop, a chain, a reserved path, an alias, an `http://` target;
  pattern parse and slug ("Ærø café!" becomes `aero-cafe`), dates, `-2` suffix, unknown field refused
  when the type is saved; old stored types still load; `Head::for_node` escapes nothing itself but
  truncates and falls back.
- web (`http.rs`): a 301 with `Location` for an old path; module path cannot be a source; redirects
  admin refuses non-administrators and external targets without permission; sitemap leaves out
  unpublished, restricted and `noindex` nodes, uses `SITE_URL` under another `Host`, gives the same
  file to a logged-in user, splits at a small page size, and is cached then dropped after a change;
  `robots.txt`; head tags present without SSR and escaped; regenerate job makes redirects.
- transfer: type with the new fields round-trips through export and import.

## Shared files touched (small, additive)
`crates/web/src/lib.rs` (routes, `sitemap_page_size`), `visitor.rs` (`head`, `document`), `node.rs`
(`show_alias`, form), `content.rs`, `content_type.rs`, `core/field.rs` (`Meta` variant), one-line arms in
`api` and `views`, `transfer/import.rs` (permission), `Layout.svelte`, `TypeForm.svelte`, `types.ts`,
`README.md`, `Cargo.toml` of `entity` (`deunicode`).

## Out of scope
- `/api/v1/route` redirect kind and `meta` in API items: after H is merged (followup; the `Head` builder is
  ready for it). The API crate is not in my list of files, so I only add match arms there.
- Term tokens in patterns, per-language paths, redirect import/export, 404 logging, `hreflang`, image sitemap,
  editable robots.txt, canonical for view pages, redirects for deleted content (410/suggestions).
