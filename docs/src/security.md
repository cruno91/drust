# Security

This page is for people who run a drust site or work on drust: how drust protects a site, which
checks run on every change, and which recognised practices they support.

## Reporting a vulnerability

Report it privately, as [`SECURITY.md`](https://github.com/cruno91/drust/blob/main/SECURITY.md)
says: through GitHub's private vulnerability reporting, under the repository's **Security** tab.
Please don't open a public issue. `SECURITY.md` also says what to include, what to expect, and
which versions get fixes.

## How drust is built to be secure

Each point says where to find it in the code.

### Memory safety

drust is written in Rust, and no crate may use `unsafe` code: `unsafe_code = "forbid"` under
`[workspace.lints.rust]` in `Cargo.toml`, which every crate inherits with `[lints] workspace = true`.
Library crates may not call `.unwrap()` or `.expect()` either (`unwrap_used` and `expect_used` are
`deny` under `[workspace.lints.clippy]`), so bad input gives an error instead of a crash.

### SQL

Most queries are written with sqlx's macros, which check them against the database schema when
the code is compiled (`.sqlx/` keeps the result, see [Working on drust](development.md)). The
queries that are put together while the site runs, for [Views](content.md) and content lists
(`crates/views/src/query.rs`, `crates/entity/src/listing.rs`), use sqlx's `QueryBuilder`: the SQL
is fixed text chosen in code, and every value is sent separately as a parameter. Nothing a visitor
types becomes part of the SQL.

### Passwords

Passwords are hashed with Argon2id, the default of the
[`argon2`](https://crates.io/crates/argon2) crate (`hash_password` and `verify_password` in
`crates/auth/src/user.rs`). A login for a name that does not exist still hashes the password, so
the response time does not tell anyone which names exist.

Wrong passwords are limited (`crates/auth/src/login_limit.rs`): 5 for one name from one network in
15 minutes, and 50 from one network in an hour, for any name. A whole IPv6 /64 counts as one
network. The attempt is counted before the password is checked, so many guesses sent at once
can't get around the limit.

### Two-factor login and single sign-on

See [Two-factor login and single sign-on](two-factor-and-sso.md) for how they work.

- Codes from an authenticator app follow RFC 6238 (`crates/auth/src/totp.rs`). A code can't be
  used twice, and wrong codes are limited: 5 for one login, and 10 for one account in 15 minutes
  from every address together (`crates/auth/src/two_factor.rs`).
- Recovery codes are kept only as hashes.
- The authenticator secrets, and the client secrets of sign-in providers, are encrypted with
  `SECRET_KEY`, using AES-256-GCM, and bound to what they are for, so a secret saved for one use
  can't be read as another (`crates/core/src/secret.rs`).
- Single sign-on uses OpenID Connect with PKCE, a `state` value and a `nonce`
  (`crates/auth/src/oidc.rs`). Linking an account by email address is off unless an administrator
  turns it on for a provider, and never applies to accounts with two-factor login or any role
  beyond "authenticated".

### Sessions and cookies

- A session is a random 256-bit token. The database keeps only its SHA-256 hash, so a copy of the
  database can't be used to log in (`new_token` and `hash_token` in `crates/auth/src/user.rs`).
  API tokens are kept the same way (`crates/auth/src/api_token.rs`).
- Sessions end after 14 days. Changing the password ends every other session, and resetting it
  ends all of them.
- The `session` cookie is `HttpOnly`, `SameSite=Lax` and `Secure` (`set_cookie` in
  `crates/web/src/session.rs`). Only `INSECURE_COOKIES=1`, for development over plain HTTP, leaves
  `Secure` out.
- Requests that change something (anything but `GET`, `HEAD`, `OPTIONS` and `TRACE`) are refused
  when the browser says they come from another site, through `Sec-Fetch-Site`, or `Origin` in older
  browsers (`guard` and `is_cross_site` in `crates/web/src/middleware.rs`).

### Security headers

Every page gets a `Content-Security-Policy` (`CONTENT_SECURITY_POLICY` in
`crates/web/src/middleware.rs`):

```text
default-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; base-uri 'self'; frame-ancestors 'none'
```

Scripts only load from the site itself, and no other site can show drust's pages in a frame.
Uploaded files are sent with `X-Content-Type-Options: nosniff` (`crates/web/src/media.rs`), and
preview links with a `Referrer-Policy`, so the secret link does not leak to other sites
(`crates/web/src/editorial.rs`, `crates/api/src/editorial.rs`). Set `Strict-Transport-Security`
at the proxy in front of drust if you want it: drust doesn't send it.

### Rate limits

Besides the login limits, the REST API allows 300 requests a minute from one network, counted by
each server for itself (`crates/api/src/rate_limit.rs`).

### Content and webhooks

- Rich text is cleaned with [ammonia](https://crates.io/crates/ammonia), which keeps only a fixed
  list of tags and attributes (`crates/core/src/html.rs`).
- Webhooks only go to public `https://` addresses. The name is looked up once, every answer is
  checked, and the request goes to the checked address, so a name can't point at the inside of the
  network (`crates/webhooks/src/guard.rs`). `WEBHOOKS_ALLOW_PRIVATE=1` turns this off, for
  development only.

### The build and CI

- Every base image in the `Dockerfile` is pinned by digest, and the program runs as a user that is
  not root, in a distroless image with no shell.
- Every action in `.github/workflows/` is pinned to a full commit SHA, with its version in a
  comment, and every image a workflow runs is pinned by digest.
- Every workflow starts with `permissions: contents: read`, and only the jobs that need more get
  it, such as `security-events: write` to upload scan results. Checkouts don't keep the token
  (`persist-credentials: false`).

## What CI scans

Each scan's results are in the repository's **Security** tab, under **Code scanning**, with one
category per tool.

### Code: CodeQL

`.github/workflows/codeql.yml`, on pull requests, on pushes to `main` and every Monday. It reads
the Rust code, the JavaScript and TypeScript of the frontend and the browser test, and the
workflows, without building them, and runs the `security-and-quality` queries
(`.github/codeql/codeql-config.yml`, which also leaves out generated files). New alerts show up on
the pull request.

The Rust integration tests (`crates/*/tests`) are left out too: they are never built into the
program, and each made-up password in them would be an alert. Unit tests inside the crates are
still read.

CodeQL doesn't read `.svelte` files, so it covers the frontend's TypeScript modules but not the
Svelte components. What covers those instead:

- Svelte escapes every value it puts into a page, as text or as an attribute, unless the
  component uses `{@html ...}`.
- `svelte-check` (`npm run check`, which `scripts/check.sh` runs) type-checks the components and
  fails on any warning, Svelte's accessibility warnings included.
- `{@html ...}` is used in three places only, and each gets HTML that the server has made safe:
  - `frontend/src/lib/FieldValues.svelte`: rich text fields, cleaned with ammonia
    (`crates/core/src/html.rs`);
  - `frontend/src/lib/Blocks.svelte`: text blocks, cleaned the same way;
  - `frontend/src/pages/Search.svelte`: search snippets, escaped first and only then marked with
    `<mark>` (`highlight` in `crates/entity/src/search.rs`).

  Keep it that way when you add one, and say in a comment where the HTML was made safe.

To run it yourself, download the [CodeQL bundle](https://github.com/github/codeql-action/releases)
into `target/tools` (the CodeQL CLI is free for open-source code), then for each language:

```sh
codeql=target/tools/codeql/codeql
SQLX_OFFLINE=true $codeql database create target/tools/db-rust --language=rust \
  --build-mode=none --source-root=. --codescanning-config=.github/codeql/codeql-config.yml
$codeql database analyze target/tools/db-rust \
  codeql/rust-queries:codeql-suites/rust-security-and-quality.qls \
  --format=sarif-latest --output=target/tools/rust.sarif
```

Use `actions` and `codeql/actions-queries:codeql-suites/actions-security-and-quality.qls` for the
workflows. JavaScript and TypeScript need Node.js, so run those in the `node:24` image with the
Linux bundle (`codeql-bundle-linux64`, or `codeql-bundle-linux-arm64` on Apple silicon), unpacked
into `target/tools/linux`:

```sh
docker run --rm -v "$PWD:/src" -w /src node:24 sh -c '
  codeql=target/tools/linux/codeql/codeql
  $codeql database create target/tools/db-js --language=javascript-typescript \
    --build-mode=none --source-root=. --codescanning-config=.github/codeql/codeql-config.yml
  $codeql database analyze target/tools/db-js \
    codeql/javascript-queries:codeql-suites/javascript-security-and-quality.qls \
    --format=sarif-latest --output=target/tools/js.sarif'
```

### Secrets: gitleaks

`.github/workflows/secrets.yml` runs [gitleaks](https://github.com/gitleaks/gitleaks) over the
commits that a pull request or a push to `main` adds, and every Monday over the whole history of
every branch and tag. A secret fails the job. The report hides the secrets themselves.

`.gitleaks.toml` keeps gitleaks' own rules and allows one file:
`crates/auth/tests/common/test_rsa.pem`, the key that the tests' pretend sign-in provider signs its
tokens with. It was made for the tests and nothing trusts it.

If a real secret is ever committed, change it at once (a new password, a new key): removing it
from the history does not help once it has been pushed.

To run it yourself over the whole history:

```sh
docker run --rm -v "$(git rev-parse --show-toplevel):/repo" \
  ghcr.io/gitleaks/gitleaks:v8.30.1 git /repo --redact
```

In a worktree, run it in a clone instead: the worktree's `.git` points outside the folder.

### Workflows: zizmor

`.github/workflows/workflow-audit.yml` runs [zizmor](https://docs.zizmor.sh) over the workflows
(and the Dependabot settings) on pull requests, on pushes to `main` and every Monday. It looks for
untrusted input in scripts, too many permissions, actions that aren't pinned, actions with known
vulnerabilities, and pinned commits that don't belong to the action they name. Every finding goes
to the Security tab; a high one fails the job.

To run it yourself (without the checks that need GitHub's API):

```sh
docker run --rm -v "$PWD:/repo:ro" -w /repo ghcr.io/zizmorcore/zizmor:1.34.0 --offline .
```

Before you push a workflow, also run [actionlint](https://github.com/rhysd/actionlint):

```sh
docker run --rm -v "$PWD:/repo:ro" -w /repo rhysd/actionlint:1.7.12
```

### Dependencies

`.github/workflows/dependencies.yml` checks drust's dependencies on every pull request, every push
to `main` and every day, because new advisories are published for code that has not changed.

- [cargo-deny](https://embarkstudios.github.io/cargo-deny/), with the rules in `deny.toml`, checks
  the Rust crates against the RustSec advisory database. It fails on a known vulnerability, an
  unsound crate, an unmaintained direct dependency, a licence that is not on the allow list (GPL,
  AGPL and LGPL never are), a wildcard version, or a crate from anywhere but crates.io. Pushes to
  `main` and the daily run also upload the advisories to the Security tab (category `cargo-deny`),
  including unmaintained crates further down the tree, as warnings.
- `npm audit` fails on high and critical advisories in the frontend's packages, which are all
  bundled into what the site serves, and reports those of the browser test.
- Dependabot (`.github/dependabot.yml`) proposes updates every week for Cargo, npm, GitHub
  Actions, the Dockerfiles and the production compose files, and opens security updates as soon
  as an advisory is published.

To run the checks yourself, see [Working on drust](development.md#dependencies).

### Container images, SBOMs and provenance

`.github/workflows/images.yml` builds the two images the `Dockerfile` makes, the program and the
page renderer, and scans each with [Grype](https://github.com/anchore/grype) for known
vulnerabilities in their system and npm packages. It runs on pull requests and pushes to `main`
that change the `Dockerfile`, `.dockerignore`, `Cargo.lock` or `frontend/package-lock.json`, and
every Monday, because new advisories appear for images that haven't changed. Every finding goes to
the Security tab (categories `grype-drust` and `grype-renderer`). The workflow fails on critical
and high vulnerabilities that have a fix. Both images are distroless: no shell and no package
manager, so there is little in them to find. Grype can't see the Rust crates compiled into the
binary or the npm packages bundled into the JavaScript: the dependency checks above cover those.

To run it yourself:

```sh
docker build -t drust .
docker run --rm -v /var/run/docker.sock:/var/run/docker.sock anchore/grype:v0.124.0 \
  docker:drust --only-fixed --fail-on high
```

Use `docker build --target renderer -t drust-renderer .` and `docker:drust-renderer` for the
renderer.

Each version tag runs `.github/workflows/release.yml`. It pushes both images to GHCR, makes
CycloneDX SBOMs of each image, of the Rust crates and of the npm packages, and signs build
provenance and SBOM attestations for each image with Sigstore. [Releases](releases.md) says how to
verify an image with `gh attestation verify` and read its SBOM.

### Running site: ZAP

`.github/workflows/zap.yml` starts a throwaway drust site in CI and scans it over HTTP with
[OWASP ZAP](https://www.zaproxy.org), using the plan in `.zap/scan.yaml`. On pull requests,
pushes to `main` and every Monday, ZAP asks for the public pages, the API (from its OpenAPI
description) and, signed in as an administrator, the admin pages. It follows their links without
sending forms, and checks every response for problems such as missing security headers, weak
cookie flags and details in error pages. The weekly run, and a run started by hand, also attack
the public pages and the API (never the admin pages), which takes about five minutes.

A high-risk alert fails the run. Each finding goes to the Security tab (category `zap`) as one
alert on `.zap/scan.yaml`, listing the paths it was found at, since code scanning only takes alerts
on files. The full HTML report, with each request and response, is kept as the run's `zap-report`
artifact. Alerts that have been looked at and
found to be false are marked as such in `.zap/scan.yaml`, each with the reason and a date to look
again.

To run it yourself, see [Testing](testing.md#scanning-with-zap).

## Practices this supports

The checks and design choices above support these practices. drust is not certified against
any of them.

### CISA Secure by Design

CISA's [Secure by Design](https://www.cisa.gov/securebydesign) guidance asks makers of software to
take ownership of their users' security outcomes, to be transparent, and to make security a
priority from the top. drust's part in some of the goals of CISA's Secure by Design pledge:

- **Multi-factor authentication:** two-factor login for everyone, and administrators can require it
  for roles.
- **Default passwords:** there are none. `drust setup admin` asks for the first password, and the
  deploy settings have no default database password or `SECRET_KEY`.
- **Reducing entire classes of vulnerability:** memory safety (Rust, with `unsafe` forbidden), SQL
  checked at compile time or sent with bound values, rich text cleaned by an allow-list, and
  webhooks kept off private networks.
- **Vulnerability disclosure policy:** `SECURITY.md` and private vulnerability reporting.
- **Secure defaults:** `Secure` cookies, email linking off, and webhooks limited to public HTTPS
  addresses, unless a setting says otherwise.

### NIST Secure Software Development Framework (SP 800-218, version 1.1)

| Practice | What supports it in drust |
|---|---|
| PO.3, Implement Supporting Toolchains | The checks run in CI (`scripts/check.sh` and the workflows above), with every tool, action and image pinned to a version or digest. |
| PO.4, Define and Use Criteria for Software Security Checks | What fails a build is written down: any secret found by gitleaks, a high zizmor finding, a vulnerable or wrongly licensed dependency (cargo-deny, npm audit), a fixable critical or high vulnerability in an image (Grype), a high-risk ZAP alert, clippy warnings, and failing tests. CodeQL alerts show on the pull request. |
| PS.1, Protect All Forms of Code from Unauthorized Access and Tampering | Workflows get read-only tokens by default, write access only per job, and keep no token in the checkout. Actions are pinned by commit. |
| PS.2, Provide a Mechanism for Verifying Software Release Integrity | Signed build-provenance attestations for each release image, checked with `gh attestation verify`. |
| PS.3, Archive and Protect Each Software Release | Each release keeps its images on GHCR, attested, with CycloneDX SBOMs of the images, the Rust crates and the npm packages (task PS.3.2). |
| PW.4, Reuse Existing, Well-Secured Software | Well-known crates for cryptography and parsing (`argon2`, `aes-gcm`, `openidconnect`, `ammonia`, `sqlx`), with cargo-deny and npm audit checking every dependency for advisories and licences (task PW.4.4). |
| PW.5, Create Source Code by Adhering to Secure Coding Practices | `unsafe` forbidden, no `.unwrap()` in library crates, queries checked at compile time. |
| PW.6, Configure the Compilation, Interpreter, and Build Processes to Improve Executable Security | The workspace lints in `Cargo.toml`, clippy with `-D warnings`, and the pinned build images in the `Dockerfile`. |
| PW.7, Review and/or Analyze Human-Readable Code to Identify Vulnerabilities and Verify Compliance with Security Requirements | CodeQL, gitleaks and zizmor on every pull request, with the results recorded in the Security tab. |
| PW.8, Test Executable Code to Identify Vulnerabilities and Verify Compliance with Security Requirements | ZAP scans a running site on every pull request, and attacks it every week. The integration tests check access control, such as permission denials and cross-site requests. |
| PW.9, Configure Software to Have Secure Settings by Default | The secure defaults listed above, and [Configuration](configuration.md), which documents each setting. |
| RV.1, Identify and Confirm Vulnerabilities on an Ongoing Basis | The daily dependency checks and Dependabot's security updates (task RV.1.1), the weekly CodeQL, gitleaks, zizmor, image and ZAP scans, which pick up new queries, rules and advisories, and `SECURITY.md` (task RV.1.3, a vulnerability disclosure policy). |

### OpenSSF Scorecard

These [Scorecard checks](https://github.com/ossf/scorecard/blob/main/docs/checks.md) look at what
this page describes:

- **SAST:** CodeQL runs on every pull request.
- **Security-Policy:** `SECURITY.md`.
- **Token-Permissions:** read-only permissions at the top of every workflow, more only per job.
- **Pinned-Dependencies:** actions pinned by commit, images by digest.
- **Dangerous-Workflow:** no workflow runs untrusted code with secrets, and zizmor checks for it.
- **License:** `LICENSE` (MIT).
- **Dependency-Update-Tool:** Dependabot.
- **Vulnerabilities:** cargo-deny, npm audit and Dependabot keep known advisories out of the
  dependencies.
- **Signed-Releases:** each release's images carry signed provenance and SBOM attestations. The
  check looks for signature files attached to the GitHub release, so it may not count attestations
  that are kept with the images.
- **SBOM:** each GitHub release has CycloneDX SBOMs attached.
