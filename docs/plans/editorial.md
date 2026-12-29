# Editorial tools: scheduling, preview links, revision compare (workstream W)

Migration `0028_scheduling.sql`. Database: `rustpal-pg-editorial` on port 55455. Sources: `drupal-gaps.md` 2.4, 2.5 and gap 12. I checked them against the code on this branch (cut from `followups`, `0001`–`0017` exist). Differences are marked **(differs)**.

## 1. Tables (one migration)

```sql
CREATE TABLE scheduled_transition (
  id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  entity_id bigint NOT NULL REFERENCES entity ON DELETE CASCADE,
  revision_id bigint NOT NULL REFERENCES revision ON DELETE CASCADE,  -- the approved version
  transition text NOT NULL,            -- transition id; 'published'/'draft' pair without a workflow
  run_at timestamptz NOT NULL,
  scheduled_by bigint REFERENCES users ON DELETE SET NULL,
  state text NOT NULL DEFAULT 'waiting',   -- waiting | done | failed
  outcome text,                        -- message shown on the content page
  finished_at timestamptz,
  created_at timestamptz NOT NULL DEFAULT now());
CREATE INDEX scheduled_transition_due ON scheduled_transition (run_at) WHERE state = 'waiting';

CREATE TABLE preview_link (
  token_hash bytea PRIMARY KEY,        -- SHA-256; the token is shown once
  entity_id bigint NOT NULL REFERENCES entity ON DELETE CASCADE,
  created_by bigint REFERENCES users ON DELETE SET NULL,
  kind text NOT NULL DEFAULT 'share',  -- share | headless
  expires_at timestamptz NOT NULL,
  revoked_at timestamptz,
  created_at timestamptz NOT NULL DEFAULT now());
```
**(differs)** The research has `last_error` and deletes nothing. I keep finished and failed rows (`state`, `outcome`) so the content page can show "Published on 3 Jan" or "Failed: you may no longer publish", and clean `done` rows after 30 days in the same task. Previews are cleaned of expired rows daily. Content type gets `preview_url: Option<String>` (config JSON, serde default, so old exports still import).

## 2. Code by crate (order kept: auth ← entity ← api ← web)

**entity** (new `schedule.rs`, `preview.rs`; small additions to `content.rs`, `content_type.rs`):
- `Schedule { id, revision, transition, run_at, by, state, outcome }`.
- `Content::schedule(node, revision_id, transition_id, run_at, by: (&Account, &AccountPermissions)) -> Result<i64>`: the revision must belong to the node (`NotFound` otherwise), `run_at` must be in the future (up to 2 years), the transition must exist in the type's workflow and be allowed from the **pinned revision's state**, and `by` must hold `use <workflow> transition <id>` (`Workflow::usable`). Types without a workflow can schedule `published`/`draft`. Only someone who may update the node can schedule.
- `Content::schedules(node)`, `Content::unschedule(node, id, by)` (same update right; waiting only).
- `Content::run_schedule(id)`: runs one claimed row. It loads the scheduler's **current** account and roles (a deleted or blocked user fails), loads the node and pinned revision, rebuilds the node with the pinned title and fields and the transition's target state, re-checks the transition from the pinned state with the fresh permissions, and saves through a new private `save_as_pinned` that skips the "latest state" test of `states_to_leave` and uses the `store(..., on_live)` path. If a newer draft waits, the pinned version goes live with `on_live = true`, so the draft keeps waiting. Note: "Published as scheduled" or "Archived as scheduled". A missing transition, removed state, revoked permission or validation error sets `state='failed'` and `outcome`, never a panic.
- `Content::run_due_schedules(limit = 50)`: claims with `FOR UPDATE SKIP LOCKED` inside a transaction that marks them, so two runners never run one row twice.
- Preview: `PreviewLinks::create(node, by, days, kind) -> token`, `revoke(node, hash_id)`, `list(node)`, `resolve(token) -> Option<EntityId>` (unknown, expired, revoked all give `None`). `ContentType::check` also checks `preview_url` (https or localhost; only `{token}` and `{path}`; no other scheme). Tokens come from `rustpal_auth::user::{new_token, hash_token}` as `account_link` does.
- Compare: `entity/src/compare.rs`, a pure function `diff(content_type, &Node, &Node) -> Vec<FieldDiff>`: `FieldDiff { name, label, changed, before: Vec<String>, after: Vec<String>, lines: Vec<Line{kind: Same|Added|Removed, text}> }`. Title, path and state are included. Text goes through a plain line diff (a small dependency-free LCS, since `similar` is not in the tree yet; I will use the `similar` crate if you prefer). Each value renders as text by field type: HTML to plain text via the sanitised `Html`, references to the target's title (access-checked in web), dates, links, numbers, lists as one line per value.

**web**:
- `schedule_task.rs`: `ScheduledTask` "publish scheduled content", every 30 s, calls `run_due_schedules`; each outcome is logged with `tracing::info!(target: "audit", ...)` (success) or `warn!` (failure), naming the node and the person. Registered where `account_tasks` is.
- Routes: `POST /node/{id}/schedule`, `POST /node/{id}/schedule/{sid}/cancel`, `POST /node/{id}/preview-links` (create, returns the URL once through a flash prop), `POST /node/{id}/preview-links/{lid}/revoke`, `GET /preview/{token}`, `POST /node/{id}/preview` and `POST /node/add/{type}/preview` (unsaved), `GET /node/{id}/compare?from=&to=`.
- Content page and edit page get a "Schedule" card (list with cancel; form: transition, date and time with the time zone shown; the browser sends UTC) and a "Preview links" card.
- History page: a radio pair per row and a "Compare" button leading to `/node/{id}/compare`, a new `Compare.svelte`.
- `visitor.rs`: `X-Robots-Tag: noindex`, `Cache-Control: private, no-store`, `Referrer-Policy: no-referrer` on preview pages, and they skip the anonymous page cache.

**api** (waits for H, see §5): `GET /api/v1/preview/{token}`, schedule endpoints, `schedules` in the item representation.

## 3. Access and security (section 4.2)
- Create, revoke and list preview links and schedules: server check `Operation::Update` on the node (plus transition permission for schedules).
- Compare: needs `ViewHistory`; every revision is checked with `can_view` as `show_revision` does; referenced titles are shown only if the visitor may view the target.
- Preview link page: shows only the one node's latest version; references inside follow ordinary access (an unpublished referenced item stays hidden). Unknown, expired and revoked tokens give the **same** 404 page. Only the hash is stored. Links are built from `SITE_URL`. Preview tokens are never written to logs (the path `/preview/…` is redacted where request paths are logged, if any are).
- Unsaved preview: needs `Create` or `Update`; runs the same validation and `fit` as a save; saves nothing, indexes no references, never cached. Rendered from the posted form, sent as an Inertia form post to a new tab.
- The scheduler's rights are re-checked at run time (see above). `scheduled_by` set to null (user deleted) fails the schedule.
- Headless `preview_url`: validated on save and on import; the token is URL-encoded on substitution; "Open preview" makes a 1-hour `headless` token.

## 4. Tests (named as sentences)
entity: a due schedule runs exactly once with two concurrent runners; a future one does not run; the pinned revision is published after a newer draft was saved and the draft still waits; a revoked permission fails the run with a message; a deleted scheduler fails the run; a transition removed from the workflow gives an error, not a panic; scheduling without the transition permission is refused; scheduling a revision of another node is refused; a past time is refused; deleting the node removes its schedules and links; cancelling stops it; the 50-row limit. Preview: token resolves only for its node; stored value is a hash; expired, revoked and unknown tokens are indistinguishable; `preview_url` refuses `javascript:` and unknown placeholders. Compare: a changed title, a changed text field, an added and removed value, an unchanged field is not marked, a reference shows the target title.
web (`http.rs`): preview page headers (`noindex`, `no-store`); people who cannot update cannot make a link; unpublished referenced content is hidden in a preview; unsaved preview creates no revision; compare refuses a revision the visitor cannot view and a revision of another node; schedule and cancel need update rights; the task logs the outcome and the history note appears. api (after H): preview returns a draft without `Authorization`.
One browser run (`scripts/e2e.sh`, with the lock) for scheduling and compare pages.

## 5. What waits for H (headless) and C (content admin)
- **Waits for H:** `GET /api/v1/preview/{token}` and the schedule endpoints (need H's representation and routing), the "Open preview" headless button's frontend contract, and firing content events from a scheduled save (it goes through `store`, so it follows automatically once H hooks it). **Please merge `followups` into this branch once H is merged**; I will do the API part after.
- **Waits for C:** a "Scheduled" column/filter in the content list and bulk scheduling. Not built; I add the data (`Content::scheduled_ids`) so C can use it.
- Everything else (entity, web, pages, task, compare, previews of unsaved changes) does not wait.

## 6. Shared files touched (small, additive)
`crates/web/src/lib.rs` (routes, module list), `crates/web/src/visitor.rs` (headers), `crates/web/src/main.rs` or wherever the task is registered, `crates/entity/src/lib.rs` and `content.rs` (new pub fns, `save_as_pinned`), `content_type.rs` (`preview_url`), `crates/transfer/src/import.rs` only if `preview_url` needs a check there, `types.ts`, `History.svelte`, `Node.svelte`, `NodeForm.svelte`, README (new section).

## 7. Out of scope
Scheduling in bulk, recurring schedules, time-zone settings per user, email on failure, API write endpoints for schedules until H, live (in-page) preview, comparing across languages (there is one), and diffing inside rich HTML markup (compared as text).
