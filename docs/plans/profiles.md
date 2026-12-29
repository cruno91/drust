# Plan: accounts and profiles (worker P) — account deletion

The other items (F1, F2, S1, A2, A3, O4) are small and follow the research rows; only deletion needs a design.

## What a foreign key to `users` does today (migrations 0001–0017, checked)

| Table.column | On delete | Effect |
|---|---|---|
| `user_roles.user_id`, `sessions.user_id`, `api_token.user_id`, `account_links.user_id` | CASCADE | roles, sessions, tokens and pending links go with the account |
| `entity.owner_id` (nodes **and** media) | SET NULL | content stays, owner becomes empty = the "anonymous owner" |
| `revision.author_id` | SET NULL | history stays, author shown as unknown |
| `jobs.payload` (`send_email`, `to` = address) | none (no key) | queued emails to the person would still be sent |
| `login_attempts.name` | none | harmless, expires |
| audit log (`tracing` target `audit`, `log_entries`) | none | keeps the event; this is wanted |

So **no migration is needed (0025 stays unused)**. Option (a) "anonymous owner" is already what `DELETE FROM users` does. Other workers' new tables that point to users (L: two-factor and SSO) must use `ON DELETE CASCADE`; I will tell the coordinator.

## Design

- `auth`: `User::delete(&mut PgConnection, id)` deletes the row (the cascades do the rest) and removes queued `send_email` jobs whose recipient is the person's address (case-insensitive, one SQL statement on `jobs`; no new dependency). Refuses (`Error::LastAdministrator`) when the account is the only active one holding `administer permissions`, so nobody locks the site. Returns the old name for the log.
- `entity/accounts.rs`: `enum ContentFate { Keep, Delete }` and `Content::delete_account(id, fate)`. One transaction: for `Delete`, delete the person's **nodes** (every revision, cache tags as `Content::delete` does, so lists and references update), then `User::delete`. **Media owned by the person is never deleted** (its files live in object storage, which this crate cannot reach): it stays with an empty owner even under `Delete`. I will say so on the confirm page.
- `web`: `POST /admin/people/{id}/delete` with `{ content: "keep" | "delete" }`, needs `administer users`, not for yourself (as `update_user`). Audit line `user deleted`, with the actor, the numeric ID and the choice, not the name or address. The people page gets a Delete button that opens a small confirm card with the choice as two radio buttons and the number of nodes the person owns ("They own 12 pieces of content."). No default selected: the administrator must choose each time.
- Closing your own account: **recommended yes**, with a new permission `cancel own account` (Drupal's "Cancel own user account"), granted to nobody by default. `POST /user/account/close` with the password; content is always kept (anonymous owner), because the permission to delete other people's work is not the person's to give away; administrators can delete content afterwards. Ends the session, sends no mail (nothing to leak), audit line `account closed by its owner`. A link in the account page shows only when the permission is held.
- Permissions added: `cancel own account` (auth), `view people's profiles` (A2, auth). Both added to `permissions()`; `import.rs` already collects the auth list.

## Tests (each fails without the change)

Auth: deleting removes sessions, tokens, links and roles; keeps nodes with empty owner; removes queued mail to the address only; refuses the last administrator. Entity: `Delete` removes nodes and revisions but keeps media, `Keep` keeps nodes. Web: needs permission; cannot delete yourself; choice is required; audit line has no email; self-close needs the permission and the right password and keeps content.

## Shared files touched

`crates/web/src/lib.rs` (two routes), `crates/transfer/src/import.rs` (call `check_change` for account settings, one line), `types.ts` (people props), `README.md`. Nothing in migrations.

## Out of scope

Deleting media with its files; erasing the name from older audit lines (the log is append-only, and the name is a username); a public profile page; "block, then delete after N days"; emailing the person before deletion.
