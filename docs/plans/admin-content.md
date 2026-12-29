# Plan: content administration (workstream C)

Items: C1 and 2.6 (content list), C2 (delete types and vocabularies), C3 (history paging). No migration is needed (0026 stays unused): everything works on existing tables.

## 1. The content list (C1, 2.6)

**Today** `admin::content` loads 100 nodes, then drops those the visitor cannot edit. Paging and counts cannot be right.

**New file `crates/entity/src/listing.rs`** (crate `entity`, additive `mod`/`pub use` lines in `lib.rs`):

```rust
pub struct ContentQuery { pub text: Option<String>, pub types: Vec<String>, pub state: Option<State>, pub page: u32 }
pub struct ContentPage { pub nodes: Vec<Node>, pub total: i64, pub page: u32, pub pages: u32 }
pub enum Visible { All, Types { any: Vec<String>, own: Vec<String>, owner: UserId }, Nothing }
pub fn visible_filter(op: Operation, account: &Account, perms: &AccountPermissions, types: &[ContentType]) -> Visible
impl Content { pub async fn list(&self, q: &ContentQuery, v: &Visible) -> Result<ContentPage> }
```

- One `QueryBuilder` query for the count and one for the page (50 per page, ordered by newest first). The visible filter is a `WHERE` fragment, values only through `push_bind`. The page number is clamped to the last page.
- The list works on the **newest version** (`latest_revision`), because that is what editors act on: its title, state and `published` flag. Today the unfiltered list used the live version and the state filter the newest; this makes them agree.
- `visible_filter` translates `Node::access` for the operation: `Update` (the default list: bypass sees all; `access content` is required; then `edit any <type> content` types, plus `edit own` types where `owner_id` is the visitor). With a state chosen the list also shows what the visitor may only *view* (reviewers, as today): `View` adds "published, or view any unpublished, or view own unpublished and owner". A type whose own/any lists are empty never matches.
- **Search is one function**: `fn push_title_match(builder, text)` (a `strpos(lower(title), lower($n))` match, in `listing.rs`). Worker S replaces only that function. `ContentQuery.text` stays a plain string.
- Old callers `recent`, `in_state` and `search` stay as they are (used by the home page, the editor link search and tests). `admin::content` stops using the first two.
- **Matrix test**: for every combination of permission set (bypass, any, own, none, view-own-unpublished, view-any-unpublished), owner (me, other, none) and published state, the list result is compared with `Node::access` on the same rows. This prevents drift.

**Route `GET /admin/content?page=&q=&type=&state=`**, page `AdminContent`: props `nodes` (with `revision`, `canEdit`, `transitions`), `total`, `page`, `pages`, `q`, `type`, `state`, `types`, `states`. The page gets a search box, a type select, the state links, a pager (same markup as `View.svelte`), a count ("123 items"), and check boxes with a bulk bar. Pages stay readable at 375 px.

## 2. Bulk actions

**Route `POST /admin/content/bulk`**, body `{ action: "delete" | { transition: "<state id>" }, items: [{ id, revision }] }`; at most 100 items (more is refused with a plain message). The visitor must be logged in; every item is checked on the server.

- **Transition**: the core of `node::change_state` moves into `pub(crate) async fn apply_transition(app, visitor, id, to, seen_revision, note) -> Result<()>` in `node.rs`, and the handler calls it. Bulk calls it per item, so the rules are identical to a single change: view access, `workflow.usable` transition permission, edit-or-reviewer rule, live-page rule, conflict on a stale `revision`, and `save_as` re-checking. This is the one change to a file outside the list (small, no behaviour change; the existing tests cover it). The first validation error of an item (for example a required field is empty) is reported as that item's reason.
- **Delete**: `Operation::Delete` on the loaded node, then `Content::delete`; audit-logged like the single delete.
- Each item runs in its own transaction (the existing calls); one failure does not stop the others.
- **Reply**: the list page again with a `report` prop: `{ done, refused: [{ id, title, reason }] }`. Reasons are plain words: "You cannot publish this.", "Someone else changed it. Open it and try again.", "The workflow does not allow this from where it is now.", "It does not exist any more."
- The UI offers only transitions that **every selected item** offers (the server sends each item's usable transitions: `workflow.usable` from the newest state). This is a convenience; the server decides.
- Cross-site POSTs are already refused by the `guard` middleware.

## 3. Deleting content types and vocabularies (C2)

**Proposal: refuse when something uses them, do not cascade.** Deleting content, terms and views behind a confirmation is hard to undo, and 2.6's bulk delete plus the type filter give a safe path ("delete the 12 articles first"). The only thing deleted along with the type is what has no meaning without it: its permissions on roles. The page asks for confirmation for that.

| What uses it | Type | Vocabulary |
|---|---|---|
| Content / terms | refuse if any node of the type exists (any version) | refuse if any term exists |
| Fields of other types | refuse if a content reference field lists it (`content_types`) | refuse if a term field uses it |
| Profile fields (`accounts` config) | same check on `fields` | same check |
| Views | refuse if a view has `content_type` = it | refuse if a view filters by a term of it (cannot happen with no terms; checked anyway) |
| Role permissions | removed in the same transaction (`create/edit/delete own/any <id> content`; `manage terms in <id>`), cache tag `roles` invalidated | same |
| Workflows | nothing to do: workflows do not list types | n/a |

- `Content::delete_type(id)` and `Content::delete_vocabulary(id)` in `content.rs`/`taxonomy.rs`. In one transaction: lock the config row `FOR UPDATE` (creating content reads it `FOR SHARE`, so nobody can create content of the type meanwhile), read the other configuration with the locking `config::list`, collect every use into one `Error::Invalid("form", ...)` message that names them ("Used by: 12 pieces of content; the field Related in Event; the view News."), then delete the config row, remove the role permissions, invalidate tags `node_list`, `roles`, `content_type:<id>`.
- **Routes**: `POST /admin/types/{id}/delete` (needs `administer content types`), `POST /admin/taxonomy/{id}/delete` (needs `administer taxonomy`; `manage terms in` is not enough). The Delete button sits on `AdminType.svelte` and `AdminTerms` page for the vocabulary; a refusal shows the message at the button (`role="alert"`). Both are audit-logged.
- Export/import already treats a missing type as deleted, so no change in `transfer`.

## 4. Paging of history (C3)

`Content::history_page(node, page, visible_unpublished: bool)` replaces the `LIMIT 100`: `LIMIT 50 OFFSET`, with a count. The per-revision check (`can_view`) in the web handler is also moved into SQL: only the `published` flag varies per revision, so the handler calls `Node::access(View)` twice (published and not) and passes whether unpublished versions may be seen. `history` and `revision` (single) keep working. `History.svelte` gets the same pager. Route `GET /node/{id}/history?page=`.

## 5. Access and security (plan 4.2)

Every route checks on the server: the list requires login and shows only what `visible_filter` allows; bulk re-checks every item; type and vocabulary deletion need their administer permissions; all SQL values use binds; no links are built from `Host`. Delete of a type is refused (not silently partial) while it is used.

## 6. Tests (named as sentences)

- entity `tests/listing.rs`: the matrix test; paging past 100 items gives correct totals and pages; the editor of type A never sees or counts type B drafts; the title match is case-insensitive and treats `%` and `_` literally; the type and state filters; page clamped.
- entity: a type is refused while content, another type's reference field, a profile field or a view uses it; an unused type is deleted and its role permissions go; the same for vocabularies (terms, term field).
- entity: history is paged and counts agree; unpublished versions are hidden from those who cannot see them.
- web `tests/http.rs`: the list pages and filters; bulk publish skips items without permission and reports them; a stale item reports the conflict; more than 100 items is refused; an editor cannot bulk delete others' content; a logged-out visitor is refused; deleting a type or vocabulary needs the permission; history page 2.
- Browser test (`scripts/e2e.sh`, with the lock) once for the list page and the 375 px width.

## 7. Shared files touched (small, additive)

`crates/entity/src/lib.rs` (mod and exports), `content.rs`, `content_type.rs` if a helper is needed, `taxonomy.rs`, `crates/web/src/lib.rs` (3 routes), `admin.rs` (content and types only), `taxonomy.rs`, `node.rs` (extract `apply_transition`, history paging), `frontend/src/lib/types.ts` (a few props), `README.md`, `crates/web/tests/http.rs`. Not touched: `views/src/query.rs`.

## 8. Out of scope

Author, date and sort filters; the dashboard lists; a duplicate action; full-text search (worker S plugs in at `push_title_match`); deleting content together with a type; deleting terms in bulk.

## Where this differs from the research

- 2.6 says the list uses `ContentListQuery` with author, date and sort; the task names only title, type and state, so I leave the rest out.
- 2.6 puts a new `access::visible_filter` in `access.rs`; I put it in `listing.rs` next to the query, because `access.rs` is shared and it is only used there.
- C2 says "refuse"; I agree, and add that role permissions are removed automatically rather than refused.

## Review fixes

- The transition rule applies to logged-in accounts only (`Node::access_in`, `visible_filter`).
- The bulk report names only content the visitor may view; for the rest it gives the number and one reason.
- Saving content locks `content_type.<id>` for sharing, which type deletion waits for and then counts under. Blocks that show on the type count as use.
- Not covered: a type saved with a term field for a vocabulary being deleted, and a view saved for a type being deleted, can still race with the deletion (administrator against administrator). Only content creation is covered.
