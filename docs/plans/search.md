# Plan: full-text search and exposed filters (workstream S)

Migration `0023_search.sql`. Follows `drupal-gaps.md` 2.1, with the changes listed at the end.

## Tables (`0023_search.sql`)

```sql
CREATE TABLE search_index (
    entity_id bigint NOT NULL REFERENCES entity ON DELETE CASCADE,
    langcode text NOT NULL,
    bundle text NOT NULL,
    revision_id bigint NOT NULL,      -- the live revision that was indexed
    document tsvector NOT NULL,
    body text NOT NULL,               -- plain text for snippets, at most 20,000 characters
    PRIMARY KEY (entity_id, langcode)
);
CREATE INDEX search_index_document ON search_index USING gin (document);
INSERT INTO jobs (kind, payload) VALUES ('search.reindex', '{"after": 0}');
```

Only the live version, and only if published, has a row. Drafts, unpublished content and a draft waiting beside
a live version never have one, so they cannot appear in results, for anyone.

## Types, by crate (order kept)

- **core**: `Html::text() -> String` (strips tags, decodes entities, a space for `<br>` and block ends; unit tests for `&amp;`,
  `&lt;script&gt;`, `<br>`). `FieldType::search_text(&self, &FieldValue) -> Option<String>`, default `None`; text, long text,
  rich text, email and link (its title) return text. Additive.
- **entity** (new `search.rs`):
  - `SearchLanguage`: enum of Postgres configurations (simple, english, german, french, spanish, italian, portuguese, dutch,
    russian, swedish, norwegian, danish, finnish). `as_str()` is bound as `$1::regconfig`; never a free string. Default `simple`.
  - `index(&mut PgConnection, &ContentType, &PluginRegistry<dyn FieldType>, &Node, revision)`: builds title (weight A),
    field text and list labels (B), term names of the node's term references (C), and writes the row. `remove(&mut conn, id)`.
  - `Content::store` calls it in the same transaction: published live version, so index it; not published, so delete the row; a
    draft waiting beside live (`waits`), so leave it. `Content::delete` is covered by `ON DELETE CASCADE`.
  - `SearchQuery { text, types, page }`, `Content::search_published(&SearchQuery) -> SearchPage { nodes, hits: Vec<Snippet>, total, pages }`.
    It uses `websearch_to_tsquery`, ranks with `ts_rank_cd(document, q, 32)`, ties by id, pages by offset, 20 a page.
    `search_index` is joined to `entity.current_revision = search_index.revision_id` and to a revision with `published`, so a stale
    row never matches. Count and page run the same SQL, so they agree.
  - Snippets: `ts_headline(body, q, 'StartSel=\u0002, StopSel=\u0003, MaxFragments=2')`; Rust HTML-escapes first, then turns the
    two control characters into `<mark>`. Never unescaped.
  - `enqueue_reindex(&mut conn)` (plain SQL into `jobs`, with no duplicate waiting; entity cannot depend on `system`) and
    `reindex_batch(after) -> Option<next>` (200 nodes by id). Called when: a term is renamed or deleted, a content type's fields
    change, `set_published` changes content (workflow change on a type, import), the search language changes.
  - The language is read from the `site` configuration (`search_language`, `#[serde(default)]`) with a small private struct, because
    `layout` is above `entity`.
- **views**: `Filter::Keywords { text }`, `SortBy::Relevance` (an error unless a Keywords filter exists), `View.exposed: Vec<ExposedFilter>`
  (`#[serde(default)]`). `ExposedFilter { key, label, kind }`, `ExposedKind::{Keywords, Term { vocabulary }, Equals { field },
  Range { field }}` (Range reads `key_from`/`key_to`, for dates and numbers). New `exposed.rs`:
  `View::with_exposed(&self, query) -> View` turns request parameters into ordinary `Filter`s, keeping only those whose
  single-filter view passes `query_errors`; anything bad means "no filter", not a 500. `query.rs` gets two small additions:
  a `Keywords` arm and the `Relevance` sort, with one `JOIN search_index` that is added only when a keyword filter exists. The
  rest of `run()` is untouched, so H's refactor stays simple. `View::exposed_errors` checks keys (unique, `[a-z0-9_]`, not `page`/`q`... 
  clashes with `page`), labels, and that fields and vocabularies exist. Term options come from `Views::exposed_options`.
- **layout**: `Site.search_language: SearchLanguage` (`#[serde(default)]`), shown on the settings form (`AdminSite.svelte`);
  a change calls `enqueue_reindex` in the same transaction.
- **extend** (`built_in.rs`): the entity module registers the `search.reindex` job handler.
- **transfer**: `Site` is already exported, so `search_language` travels with it; `import` rejects an unknown value (it is an enum, so
  parsing fails with the existing error) and exposed filters go through `View::errors`. Tests for both. Import enqueues a reindex.

## Routes and pages (crates/web)

- `GET /search?q=&type=&page=` in new `web/src/search.rs`, one line in `lib.rs`. It needs `access content`. Without `q` it shows the
  empty form. Page `Search.svelte`: form with a label, type select, results with title link, highlighted snippet, type, and paging.
  Not cached (it answers with `visitor.page`), so the cache cannot fill with one-off queries.
- Views: `views::show` reads exposed parameters from the URL, runs `view.with_exposed`, and sends the form definition
  (`exposed: [{key,label,kind,value,options}]`) to `View.svelte`, which renders a GET form with the values kept in the URL and
  paging links that carry them. A view with a keyword filter is not cached; others stay cached.
- Admin: `AdminView.svelte` gets a section to add exposed filters, and a `Keywords` filter and `Relevance` sort choice.
- Status page: a `StatusCheck` "Search index" (indexed against published nodes, and whether a reindex job is waiting). No rebuild
  button this round; the job runs on migration, on import and when settings change.

## Access and security (4.2)

Results come from SQL that already limits to published live versions; the permission `access content` is required by the route and
by the view, which is exactly what `Node::access(View)` demands of a published node. A test pairs the two so they cannot drift.
No user text reaches SQL except through `push_bind`/`$n`; the language is an enum; snippets are escaped before `<mark>`.
Exposed values are length-capped (200 chars) and parsed into typed filters.

## Page cache (`middleware.rs`)

Today's key is `inertia + full URI`, so `q` already varies it. Small change: the key sorts the query parameters, so equal
searches share an entry and parameter order cannot multiply entries. Tests: two different `q` values give different pages,
and a keyword page is not stored.

## Tests

core: `Html::text`. entity (db): "running" finds "run" (english); a draft beside live is not found but its live text is; unpublishing,
deleting, and a workflow change remove the hit; term name searchable, rename reindexes; title ranks above body; quoted phrase and
`-word`; snippet with `<script>` escaped; reindex job indexes content from before; counts equal results for a visitor without
`access content` (denied) and anonymous. views: exposed term, equals, range, keyword; bad value gives the unfiltered list; relevance
without keywords is an error; old saved views load. web: `/search` status codes, 403 without permission, no unpublished content,
`<mark>` present, view page keeps values in links, cache varies by `q`. transfer: round trip of `search_language` and exposed filters.

## Shared files touched (small, additive)

`core/field.rs`, `core/html.rs`; `entity/content.rs` (two calls), `entity/taxonomy.rs`, `entity/lib.rs`; `views/view.rs`, `views/query.rs`,
`views/lib.rs`; `layout/site.rs`; `extend/built_in.rs`; `web/lib.rs` (one route), `web/views.rs`, `web/middleware.rs`, `web/reports.rs`;
`transfer/import.rs`; `types.ts`, README. `crates/web/tests/http.rs`: new tests appended.

## Out of scope

`GET /api/v1/search` (crates/api is not in my list, and H reshapes the API), a `search_form` block type (layout block types),
a rebuild button, multilingual indexing (the key is already `(entity_id, langcode)`), fuzzy matching, synonyms, search of drafts.

## Where I differ from drupal-gaps.md

1. Primary key `(entity_id, langcode)`, as the report itself recommends in "Risks".
2. Reindex enqueued through plain SQL in `entity`, since `entity` cannot depend on `system`; the handler lives in `extend`.
3. The query joins `revision_id = current_revision` and `published`, so a missed update can never leak content.
4. No API search and no block (see out of scope). The status check has no button.

## For C (content admin) and the title search

C keeps `Content::search` for the admin list. I cannot switch it to the index as it is: the index holds only published live text, and
the admin list must find drafts. Options: (a) leave it a title search (my recommendation: admins want titles, including drafts);
(b) after both merge, switch only the public-facing callers (the content picker `web/layout.rs::search_content` also shows drafts, so
it stays too); (c) a later second index for latest versions, filtered by SQL on owner/permission. Only (c) allows full-text for editors.

## Question

Is it acceptable that editors, even those who may view drafts, never find unpublished content on `/search`? That is what keeps results
and counts identical for everyone.
