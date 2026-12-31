# Working on drust

Set up a development site first ([Install and run](getting-started.md)).

## Everyday commands

| Task | Command |
|---|---|
| Run every check before a commit | `scripts/check.sh` |
| Open every page in a browser, with each theme | `scripts/e2e.sh` (screenshots in `e2e/screenshots/`) |
| Test | `cargo test --workspace` |
| Lint | `cargo clippy --workspace --all-targets -- -D warnings` |
| Format | `cargo fmt --all` |
| Check the frontend | `docker compose run --rm frontend npm run check` |
| Rebuild the frontend as you edit | `docker compose run --rm frontend npx vite build --watch` |

## SQL queries

SQL queries are checked against the database at compile time, using
[sqlx](https://github.com/launchbadge/sqlx). The saved query data in `.sqlx/` lets the project build
without a database.

After you change a query, install `sqlx-cli` and update the saved data:

```sh
sqlx migrate run --source crates/db/migrations
cargo sqlx prepare --workspace -- --all-targets
```

Commit the changes in `.sqlx/`, new files included.

## Continuous integration

`.github/workflows/check.yml` runs on every pull request and every push to `main`:

1. `scripts/check.sh` against a Postgres service: formatting, migrations, clippy, tests, saved query
   data and the frontend.
2. The browser test, `scripts/e2e.sh`.

It fails if a commit leaves `.sqlx` or formatting out of date. Screenshots from a failed browser
test are kept as an artifact of the run. The workflow needs no secrets. The first run is slow
because nothing is cached yet.

## Dependencies

`.github/workflows/dependencies.yml` checks drust's dependencies on every pull request, every push
to `main` and every day, since new advisories are published for code that has not changed:

- [cargo-deny](https://embarkstudios.github.io/cargo-deny/), with the rules in `deny.toml`, fails
  on a crate with a known vulnerability or that is unsound, a direct dependency that is no longer
  maintained, a licence that `deny.toml` does not allow (GPL, AGPL and LGPL never are), a wildcard
  version, or a crate from anywhere but crates.io. Yanked versions, crates in two versions, and
  unmaintained crates further down the tree are reported as warnings. The daily run and pushes to
  `main` also put the advisories in the repository's Security tab.
- `npm audit` fails on high and critical advisories in `frontend/`, dev dependencies included,
  because they are bundled into the JavaScript the site serves. The browser test's packages in
  `e2e/` never reach a site, so their advisories are only reported.

To run them yourself, install cargo-deny once (the version the workflow uses), then:

```sh
cargo install cargo-deny --version 0.22.3 --locked
cargo deny check
docker run --rm -v "$PWD/frontend:/app" -w /app node:24 npm audit --audit-level=high
docker run --rm -v "$PWD/e2e:/app" -w /app node:24 npm audit
```

When one fails:

- **A vulnerability:** read the advisory; the message names the version that fixes it. Update that
  crate alone (`cargo update -p <crate>`) or the npm package
  (`docker compose run --rm frontend npm update <package>`), run `scripts/check.sh`, and commit
  the lock file. If no fixed version exists yet, or drust does not use the affected part, say so
  in an issue; an `ignore` entry in `deny.toml` needs a comment saying why and when to look at it
  again.
- **An unmaintained crate:** find a maintained replacement, as the advisory suggests, and change
  the dependency.
- **A licence:** pick another crate. A crate under a licence that is not allowed is only taken in
  by an exception for that crate in `deny.toml`, with a comment saying why it is compatible with
  drust's MIT licence.
- **A wildcard or a git source:** give the dependency a version from crates.io.

[Dependabot](https://docs.github.com/en/code-security/dependabot) (`.github/dependabot.yml`) opens
pull requests every Monday for Cargo, npm, GitHub Actions, the Dockerfiles and the production
compose files, with the minor and patch updates of each together in one pull request. It only
offers versions that are at least 7 days old. Major versions of Docker images (Postgres, Node, Rust,
Caddy) and the template's `drust` tag are updated by hand. When an update moves the `rust` image to
a new version, move `dtolnay/rust-toolchain` in `check.yml` and `dependencies.yml` to the branch of
the same version in that pull request. Security updates are separate: the owner turns them on in
**Settings > Advanced Security > Dependabot security updates**, and Dependabot then opens one as
soon as an advisory is published.

## Documentation

These docs are an [mdBook](https://rust-lang.github.io/mdBook/) in `docs/`. To preview them as you
edit:

```sh
cargo install mdbook --version 0.5.4
mdbook serve docs --open
```

`.github/workflows/docs.yml` publishes them to GitHub Pages on every push to `main` that changes
`docs/`.
