# UI refresh: shadcn-svelte, and WCAG 2.2 AA

Status: **approved** on 2026-12-29, with every recommendation below.

## Goal

Rebuild the administration interface and the default public theme on
[shadcn-svelte](https://shadcn-svelte.com) (Tailwind CSS v4 and bits-ui), so they look much better and
meet WCAG 2.2 level AA. Fjord moves to the new tokens too, so that both themes keep working.

## Where things stand

- 90 frontend files, about 7,100 lines. One hand-written `app.css` (555 lines) styles bare elements and a
  few global classes (`.field`, `.card`, `.row`, `.muted`, `.error`, `button.secondary`, and so on).
- Themes only set CSS variables (`--text`, `--surface`, `--accent`, …), using `light-dark()`, so dark mode
  follows the OS. `crates/web/tests/http.rs::every_theme_only_sets_known_variables` enforces this.
- The admin interface is a flat admin bar on top of the same single-column layout as the public site.
- Accessibility today: labels, landmarks, `role="status"` and `role="alert"` on messages, and a
  focus outline. Missing: a skip link, focus and announcements when Inertia changes page, 24×24px
  targets, and 3:1 contrast on input borders. Nothing tests accessibility.
- Module and site pages (`template/modules/hello`) use `$lib/...` components and the global classes.

## Licences

All the new dependencies are permissive, so drust stays MIT:

| Package | Licence | Where |
|---|---|---|
| shadcn-svelte components (copied into the repo) | MIT | frontend |
| bits-ui, tailwind-variants, tailwind-merge, clsx, tw-animate-css | MIT | frontend |
| tailwindcss, @tailwindcss/vite | MIT | frontend (build) |
| @lucide/svelte | ISC | frontend |
| @axe-core/playwright, axe-core | **MPL-2.0** | `e2e/` only, never shipped |

No Drupal (Claro, Olivero) markup, CSS or icons are used.

## Design

### 1. Tokens and the theme contract

Themes still **only set CSS variables**, but the variables become shadcn's names plus a few of drust's
own. Each colour is a `light-dark()` pair of hex colours, which the contrast test can parse:

```
--background --foreground --card --card-foreground --popover --popover-foreground
--primary --primary-foreground --secondary --secondary-foreground
--muted --muted-foreground --accent --accent-foreground
--destructive --destructive-foreground --success --success-foreground --warning --warning-foreground
--border --input --ring --radius
--sidebar --sidebar-foreground --sidebar-primary --sidebar-primary-foreground
--sidebar-accent --sidebar-accent-foreground --sidebar-border --sidebar-ring
--font-body --font-heading --content-width
```

`app.css` maps them into Tailwind with `@theme inline`. Dark mode stays a `light-dark()` pair, and
Tailwind's `dark:` variant follows the same choice (see question 1).

The old names (`--text`, `--surface`, …) go away. There is no release tag yet, so this is the cheap
moment to break the contract. `docs/src/themes.md` and the changelog explain the change.

**Contrast is tested, not hoped for.** A new Rust unit test, next to the existing theme test, parses
every theme's `theme.css`, converts `oklch()` and hex to sRGB, and checks these pairs in light and dark:

- text pairs (`foreground`/`background`, `muted-foreground`/`background`, `muted-foreground`/`muted`,
  every `X-foreground`/`X`, `primary`/`background` for links) at **≥ 4.5:1** (1.4.3);
- `input`/`background`, `ring`/`background`, `border` of checkboxes and switches at **≥ 3:1**
  (1.4.11). shadcn's defaults fail this: a light grey input border is about 1.3:1, and the ring is
  drawn at 50% opacity. drust's tokens fix both.

### 2. Components

- `frontend/src/lib/components/ui/`: shadcn-svelte components added with its CLI (`components.json`
  set up for plain Vite with the existing `$lib` alias), then edited where they miss AA. The set:
  button, input, textarea, label, checkbox, radio-group, switch, card, table, badge, alert, dialog,
  alert-dialog, dropdown-menu, sheet, sidebar, breadcrumb, tabs, tooltip, pagination, separator,
  skeleton, collapsible.
  - **Selects stay native `<select>`**, styled to match. They work with Inertia forms and SSR, and
    the browser and assistive technology handle them best.
  - The changes to the copied components: solid 2px focus ring with offset; checkbox, radio and
    switch hit areas of at least 24×24px (2.5.8); icon-only buttons always get an `aria-label`;
    animations off under `prefers-reduced-motion`.
- `frontend/src/lib/ui/`: drust's own building blocks on top of them. Module and site pages use
  these too:
  - `Field`: label, description and error. It sets `id`, `aria-describedby` and `aria-invalid` on
    its control through context. It keeps the current `label`/`error` props, so existing pages and
    module pages still work.
  - `Fieldset`: for groups of radios and checkboxes, with a `legend`.
  - `PageHeader`: title, description, breadcrumbs and actions.
  - `DataTable`: a responsive table that stacks on phones (as `table.stacked` does now), with
    `scope`, an optional caption and a checkbox column for bulk actions.
  - `Notice`: `role="status"` for information and `role="alert"` for errors. Notices stay until
    dismissed; there are no toasts that disappear by themselves.
  - `ConfirmDialog` (alert-dialog) to replace `confirm()` before deleting.
  - `Pager`, `EmptyState`, `FormActions`.
- A **base layer** in `app.css` styles bare `h1`–`h3`, `a`, `p`, `table`, `input`, `select` and
  `button` sensibly, so a module page that uses no components still looks like it belongs. The old
  global classes (`.muted`, `.error`, `.row`, `.card`, `.field`) stay as small `@apply` aliases for one
  release, marked as deprecated in the docs.

### 3. Navigation within the app

Inertia changes pages without loading them, so the browser announces nothing. A `RouteAnnouncer` in
the root layout:

- reads the new page title into an `aria-live="polite"` region (4.1.3);
- moves focus to the page's `<h1>`, which gets `tabindex="-1"` (2.4.3), except after a form posts
  back to the same page with errors, where focus goes to the first invalid field instead.

Every layout starts with a **skip link** to `#main` (2.4.1). Sticky headers set `scroll-padding-top`,
so a focused element is never hidden under them (2.4.11).

### 4. Administration shell

`AdminLayout` uses shadcn's Sidebar:

- a sidebar with the site name and "View site", the admin links in groups, and a user menu at the
  bottom (account, two-factor, log out); it collapses to icons on desktop and becomes a Sheet (a
  modal drawer, with focus trapped and returned) under 48rem;
- a top bar with the sidebar toggle and breadcrumbs, and the `PageHeader` of each page under it;
- a content width of 72rem, with wide tables scrolling inside their card, not the page (1.4.10).

**Groups need a small Rust change** (question 2): `AdminLink` gets an optional `group`
(`Content`, `Structure`, `Appearance`, `People`, `Configuration`, `Reports`, or a module's own),
which `ShownLink` serialises. The built-in modules set it. Links without one go under "Other". This
touches `crates/extend` (`link.rs`, `built_in.rs`, `webhooks.rs`) and the `adminLinks` prop in
`crates/web/src/visitor.rs`, plus the modules docs.

On public pages, signed-in people keep a slim admin bar on top of the theme. It is rebuilt with the
same components, and its links fold into a dropdown menu on phones.

### 5. Default public theme

`SiteLayout` replaces the public half of today's `Layout.svelte`:

- a header with the site name, the header blocks and the log-in link; the main menu folds into a
  Sheet on phones, with a real `<button aria-expanded>`;
- content in a readable column, with an optional sidebar; the footer regions in a grid;
- typography: a type scale, `--font-heading`, and prose styles for rich text written by hand in
  `app.css` (no typography plugin), including visible link underlines in text (1.4.1);
- the Node page, teasers, view displays (list, grid, table), search with its filters, the pager,
  and the error and notice pages all moved to the components.

Fjord keeps its own `Layout.svelte` (centred header, one column) and moves to the new tokens.

### 6. Pages

Every page in `pages/` moves to the components and `PageHeader`. The groups:

| Group | Pages |
|---|---|
| Account | Login, LoginCode, Register, ResetRequest, ResetPassword, ConfirmLink, Account, AccountTwoFactor |
| Content | AdminContent, NodeAdd, NodeForm, NodeSchedule, History, Compare, Revision |
| Structure | AdminTypes, AdminType, AdminWorkflows, AdminWorkflow, AdminTaxonomy, AdminTerms, AdminViews, AdminView, AdminMenus, AdminMenu, AdminBlocks, plus `TypeForm`, `FieldEditor`, `WorkflowForm` |
| Media | AdminMedia, AdminMediaItem, AdminImageStyles, plus `MediaBrowser`, `MediaDialog`, `MediaInput` |
| People and settings | AdminPeople, AdminPerson, AdminPermissions, AdminAccountSettings, AdminSso, AdminSite, AdminWebhooks, AdminWebhook, AdminWebhookSecret, AdminRedirects, AdminLogs, AdminStatus |
| Public | Home, Node, View, Search, Error, Notice |

The rules on every page:
- one `<h1>`, headings in order (1.3.1, 2.4.6);
- every control has a visible label, and its error is in text, tied to it, and announced (3.3.1,
  3.3.2, 3.3.3);
- authentication: `autocomplete` on every account field, a show-password toggle, paste always works,
  and `autocomplete="one-time-code"` with `inputmode="numeric"` on code fields (3.3.8);
- states and statuses are badges with text, never colour alone (1.4.1);
- the permissions grid gets a header row and column that stay in view, and real `<th scope>` cells;
- the rich-text toolbar becomes a `role="toolbar"` with roving tabindex and visible pressed state;
- reordering (menus, blocks, fields) stays weight fields and up/down buttons, never dragging only
  (2.5.7);
- help and contact links sit in the same place on every page (3.2.6).

## Verification

1. `scripts/check.sh` stays green: Rust tests (including the theme and contrast tests), clippy, and
   `svelte-check --fail-on-warnings`, which also reports Svelte's own accessibility warnings.
2. **axe in the browser test.** `e2e/smoke.spec.ts` runs `@axe-core/playwright` with the tags
   `wcag2a wcag2aa wcag21a wcag21aa wcag22aa` on every public and admin page it already visits, for
   each theme, in light and dark, at desktop width and at 320px. Any violation fails the test.
3. New keyboard tests in `e2e/a11y.spec.ts`: the skip link; reaching every sidebar link; opening and
   closing the mobile menu and a dialog with the keyboard, with focus returned; the announcer after a
   navigation; focus on the first invalid field after a failed form; no horizontal scroll at 320px
   (1.4.10); text-spacing overrides (1.4.12) cause no clipping.
4. Screenshots of every page, as now, for a person to look at.
5. **What automation cannot prove.** Automated tools catch only part of WCAG. Before calling it done, a
   person should do a short manual pass with VoiceOver and with 200% zoom on: logging in with two
   factors, adding content with media, the content list with bulk actions, and the permissions page.
   I will write that checklist into `docs/src/accessibility.md`, along with an accessibility
   statement and how to run the tests.

## Order of work

Each step leaves `main` working and the checks green.

1. **Foundation.** Tailwind v4 and shadcn-svelte in Vite, `components.json`, tokens for default and
   Fjord, base layer, the updated theme test and the new contrast test, axe in the browser test
   (with a list of today's failures to start from).
2. **Building blocks.** `lib/ui/*`, skip link, `RouteAnnouncer`.
3. **Admin shell.** `AdminLayout`, the public admin bar, and `group` on admin links (if approved).
4. **Admin pages**, by the groups above. These can go to parallel workers once 1–3 are merged.
5. **Default theme** and the public pages, then Fjord.
6. **Docs:** `themes.md`, `modules.md` (groups and components), `development.md`, the new
   `accessibility.md`, and the changelog.
7. **Full verification:** every check, axe with no violations, keyboard tests, screenshots.

## Decisions (2026-12-29)

1. **Light and dark switch:** yes. A Light / Dark / System switch, kept in a cookie that the server
   reads, so `crates/web` writes `data-mode` on `<html>` and the first paint is right.
2. **Admin link groups:** yes. `AdminLink` gets an optional `group`.
3. **Theme variables:** renamed to shadcn's names now, with no aliases.
4. **axe-core (MPL-2.0):** allowed as a dev dependency of `e2e/` only.
5. **How it runs:** steps 1 to 3 in the coordinator's session, then Orca workers for the page groups
   of step 4 (and the public theme of step 5), merged into the `ui-refresh` branch.
