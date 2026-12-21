#!/usr/bin/env bash
# Runs every check that has to pass before a commit, in the checkout it is in.
#
# Needs DATABASE_URL, in the environment or in .env, and Docker for the
# frontend. Set SKIP_FRONTEND=1 to leave the frontend out.
set -euo pipefail
cd "$(dirname "$0")/.."

# A DATABASE_URL that is already set wins over .env, so that checks can run
# against another database than the site's own.
preset="${DATABASE_URL:-}"
if [ -f .env ]; then
  set -a
  # shellcheck disable=SC1091
  . ./.env
  set +a
fi
if [ -n "$preset" ]; then
  export DATABASE_URL="$preset"
fi
: "${DATABASE_URL:?Set DATABASE_URL, in the environment or in .env}"

# sqlx-cli applies migrations and saves the query data in .sqlx.
if ! command -v sqlx > /dev/null || ! command -v cargo-sqlx > /dev/null; then
  if [ ! -x target/tools/bin/sqlx ]; then
    cargo install sqlx-cli --version 0.9.1 --no-default-features \
      --features postgres,rustls --locked --root target/tools
  fi
  PATH="$PWD/target/tools/bin:$PATH"
fi

step() { printf '\n== %s\n' "$1"; }

step "format"
cargo fmt --all
step "migrations"
sqlx migrate run --source crates/db/migrations
step "clippy"
cargo clippy --workspace --all-targets -- -D warnings
step "tests"
cargo test --workspace
step "query data"
cargo sqlx prepare --workspace -- --all-targets
SQLX_OFFLINE=true cargo check --workspace --tests

if [ "${SKIP_FRONTEND:-}" != 1 ]; then
  step "frontend"
  docker run --rm -v "$PWD/frontend:/app" -w /app node:24 sh -c \
    '[ -d node_modules ] || npm ci --no-fund --no-audit; npm run -s check && npm run -s build'
fi

printf '\nAll checks passed.\n'
