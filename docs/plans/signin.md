# Plan: two-factor login and single sign-on (workstream L)

Migration `0027_signin.sql`. Two-factor is built and merged-ready first; SSO is the second half.

## Shared helper (agree once, with H)

I do **not** build the `SECRET_KEY` code. H owns it in `crates/core/src/secret_key.rs`. The interface I need:

```rust
pub struct SecretKey(/* 32 bytes */);
impl SecretKey {
    pub fn parse(base64: &str) -> Result<Self, SecretKeyError>;        // exactly 32 bytes
    pub fn from_env() -> Result<Option<Self>, SecretKeyError>;          // None when unset
    /// AES-256-GCM, random nonce prepended. `purpose` is bound in as associated data, so a
    /// webhook secret cannot be pasted into a two-factor column.
    pub fn seal(&self, purpose: &str, plain: &[u8]) -> Vec<u8>;
    pub fn open(&self, purpose: &str, sealed: &[u8]) -> Result<Vec<u8>, SecretKeyError>;
}
```

`App` holds `Option<Arc<SecretKey>>`. My purposes: `"totp"`, `"oidc-client"`, `"oidc-login"`. If H has not merged when I start building, the coordinator picks one author of this file; I only need the signatures above.

## Tables (`0027_signin.sql`)

- `user_totp(user_id PK, secret bytea sealed, confirmed_at, last_step bigint)` and `recovery_code(user_id, code_hash bytea, used_at, PK(user_id, code_hash))`, as in the research report. Codes: 10 of 10 random characters, SHA-256 hashed, shown once.
- `login_challenge(token_hash PK, user_id, expires_at, attempts int)`: 5 minutes; deleted after 5 wrong codes.
- `sessions` gets `via_sso boolean NOT NULL DEFAULT false` (additive).
- `oidc_provider(id text PK slug, label, issuer, client_id, client_secret bytea sealed, enabled)`. **Not** in config or export, because of the secret; the export docs say so.
- `oidc_login(state_hash bytea PK, provider, secret bytea sealed {nonce, pkce verifier}, link_user_id bigint NULL, expires_at)`: one row per sign-in in progress.
- `user_identity(provider, subject, user_id, PK(provider, subject))`.

**Deleting a user.** Every table above that points at `users` (`user_totp`, `recovery_code`, `login_challenge`, `oidc_login.link_user_id`, `user_identity`) uses `ON DELETE CASCADE`, because accounts are removed with a plain `DELETE FROM users`. A test deletes a user and checks that all those rows are gone.

## Code, by crate (crate order kept)

- `auth`: `totp.rs` (RFC 6238, SHA-1, 6 digits, ±1 step; new deps `hmac`, `sha1`; base32 by hand, 20 lines), `two_factor.rs` (enrol start/confirm, verify code with `last_step` replay refusal, use recovery code, regenerate, disable, admin reset, `is_enrolled`), `oidc.rs` (providers CRUD, begin, finish, identity find/link/unlink; dep `openidconnect` for discovery, PKCE, state, nonce and ID token checks).
  - `User::log_in` keeps its signature but returns `None` for someone who needs a second step; the new `User::log_in_step` returns `Session(token) | Challenge(token)`. `User::complete_challenge(token, code, address)` creates the session. Session creation moves into one `start_session(user, via_sso)`.
  - Code entry uses `login_limit::start(db, "totp:{id}", address)` (5 per 15 minutes per person, 50 per network) plus the per-challenge cap.
- `entity/accounts.rs`: `AccountSettings.two_factor_roles: Vec<RoleId>` (`#[serde(default)]`, so old export files still import). Transfer checks the roles exist, as it does for other role references.
- `web`: `two_factor.rs` (pages and routes below), `sso.rs` (start, callback, link, unlink, admin providers), a small addition to `middleware::identify` for enrolment, a few lines in `session.rs`, `admin.rs`, `lib.rs`, the status page (warn when `SECRET_KEY` is missing and two-factor or SSO is in use).

## Rules and security

- **Login.** A correct password for someone with confirmed TOTP creates a challenge and an HttpOnly cookie (`login_challenge`, 5 minutes, path `/user/login`), never a session. The code page is the same for every challenge state; a missing or expired challenge goes back to login. Wrong name and wrong password still answer identically, and a wrong code says only "The code is incorrect."
- **Password reset** does not log in, so the next login asks for the code as usual.
- **Enrolment middleware.** Logged-in, not `via_sso`, holds a role in `two_factor_roles`, no confirmed TOTP: GET pages redirect to `/user/account/two-factor`, every other method answers 403, except two-factor routes and logout. Checked on the server in `identify`, so module routes are covered. API tokens are not affected (documented).
- **Turning off.** Allowed for people not in a required role, after password and a code. Required roles cannot. Recovery-code regeneration needs a code.
- **Admin reset** `POST /admin/people/{id}/two-factor/reset` needs `administer users`; removes secret, codes and challenges; written to the `audit` log with who did it and to whom. Also `rustpal user reset-two-factor <name>` if `main.rs` has a CLI to hang it on (for a lost `SECRET_KEY`).
- Enrolling and SSO refuse to work without `SECRET_KEY` (clear message; nothing is half-stored).
- **OIDC.** Admin enters issuer (https required, loopback http allowed for tests), client ID and secret (sealed; never shown again, blank on edit keeps it). Flow: `GET /user/sso/{provider}` makes state, nonce and PKCE (S256), sets a `sso_state` cookie holding the state, stores the rest sealed, redirects. The callback needs cookie state = query state = a live row (consumed once), then checks the ID token (signature, issuer, audience, expiry, nonce).
  - Known `(provider, subject)` logs in. Otherwise, with `email_verified` true: an existing active account with that address (and a confirmed email on our side) gets linked; no account follows the registration setting (`AdminsOnly` creates nothing, `Visitors` creates an active account with an unusable random password, `VisitorsWithApproval` creates a pending one). Unverified or missing email creates and links nothing.
  - Linking from a logged-in person: `GET /user/account/sso/{provider}` stores `link_user_id`; the callback links only if the same user still holds the session. An identity already linked to another account is refused.
  - **Every failure shows one page**: "Sign-in did not work. Try again, or log in another way." No difference between unknown, unverified, closed registration or blocked. Sessions from SSO are `via_sso`; the provider's MFA applies (documented). Start is limited with `login_limit` by network.
- Links and the callback URL come from `SITE_URL` only.

## Routes and pages (new Svelte pages; edits to shared pages are one block each)

`/user/login/code` (LoginCode), `/user/account/two-factor` and `/user/account/two-factor/{start,confirm,disable,recovery}` (AccountTwoFactor, linked from Account), `/user/sso/{id}` and `/user/sso/{id}/callback`, `/user/account/sso/{id}` and `.../unlink`, `/admin/people/sso` + `/admin/people/sso/{id}[/delete]` (AdminSso, needs `administer users`), `/admin/people/{id}/two-factor/reset` (button in AdminPeople). Login gets one button per enabled provider; AdminAccountSettings gets role checkboxes.

## Tests (names as sentences)

Auth: RFC 6238 vectors; a code from the next step passes and two steps off fails; a reused code is refused; a secret is stored sealed (stored bytes do not contain the base32 secret); a recovery code works once and is stored only as a hash; the code limit; five wrong codes end the challenge; no session exists before the second step; expired challenge refused.
Web (`crates/web/tests`): login without TOTP unchanged; with TOTP no session cookie until the code; required role is redirected on pages and refused on POSTs until enrolled; required role cannot turn it off; reset flow still asks for the code; admin reset needs the permission and is logged; non-admin refused.
OIDC with a mock provider (axum server, discovery, JWKS, token endpoint; ID tokens signed with a fixed test RSA key through `openidconnect`'s signer): state mismatch, missing cookie, nonce mismatch and wrong audience are refused; unverified email creates nothing; verified email links to the matching account; no match + `AdminsOnly` creates nothing; `Visitors` creates; approval mode creates pending; a linked identity logs in; explicit link works and cannot take another user's identity; every failure answers with the same page; the secret is not in export or any page.
Entity/transfer: `two_factor_roles` round-trips; old files without it import.

## Shared files touched (small, additive)

`web/lib.rs` (routes, `App.secret_key`), `middleware.rs` (enrolment check), `session.rs` (login step, `start_session`), `admin.rs`, `account.rs` (one prop), `auth/lib.rs`, `auth/user.rs` (session creation extracted), `entity/accounts.rs`, `transfer/import.rs` (role check only), `types.ts`, `Login.svelte`, `Account.svelte`, `AdminPeople.svelte`, `AdminAccountSettings.svelte`, `AdminStatus` data, `README.md`, root `Cargo.toml` (`hmac`, `sha1`, `openidconnect`).

## Out of scope

SAML; SSO group-to-role mapping; WebAuthn/passkeys; SMS codes; two-factor for API tokens; trusting a device; exporting providers.
