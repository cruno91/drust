#!/usr/bin/env bash
# Opens every page in a real browser, with each theme, on a throwaway site.
#
# It starts its own database (port 55448) and page renderer (port 13715), runs
# the site on port 3100, and removes them all afterwards. The site's own
# database is never used. Screenshots end up in e2e/screenshots/.
#
# Build the frontend first (scripts/check.sh does).
set -euo pipefail
cd "$(dirname "$0")/.."

db=drust-pg-e2e
ssr=drust-ssr-e2e
work=$(mktemp -d)
server=

cleanup() {
  if [ -n "$server" ]; then kill "$server" 2>/dev/null || true; wait "$server" 2>/dev/null || true; fi
  docker rm -f "$db" "$ssr" >/dev/null 2>&1 || true
  rm -rf "$work"
}
trap cleanup EXIT

if [ ! -f frontend/dist/ssr/ssr.js ]; then
  echo "Build the frontend first: scripts/check.sh" >&2
  exit 1
fi

docker rm -f "$db" "$ssr" >/dev/null 2>&1 || true
docker run -d --name "$db" -e POSTGRES_USER=drust -e POSTGRES_PASSWORD=drust \
  -e POSTGRES_DB=drust -p 127.0.0.1:55448:5432 postgres:18 >/dev/null
docker run -d --name "$ssr" -p 127.0.0.1:13715:13714 \
  -v "$PWD/frontend/dist/ssr:/app:ro" node:24 node /app/ssr.js >/dev/null
until docker exec "$db" pg_isready -U drust -d drust >/dev/null 2>&1; do sleep 1; done
sleep 2

# These win over .env, so the site's own database is never touched.
export DATABASE_URL=postgres://drust:drust@127.0.0.1:55448/drust
# On Linux the browser's container reaches the site from outside, so CI sets
# E2E_BIND=0.0.0.0. Docker Desktop reaches the loopback address.
export ADDRESS=${E2E_BIND:-127.0.0.1}:3100
export SITE_URL=http://host.docker.internal:3100
export INSECURE_COOKIES=1
export MEDIA_DIR="$work/media"
export SSR_URL=http://127.0.0.1:13715
# Two-factor login and single sign-on need it.
export SECRET_KEY=$(openssl rand -base64 32)
mkdir -p "$MEDIA_DIR"

SQLX_OFFLINE=true cargo build -q -p drust
password=$(openssl rand -hex 12)
echo "$password" | target/debug/drust setup admin >/dev/null 2>&1

target/debug/drust >"$work/server.log" 2>&1 &
server=$!
for _ in $(seq 1 30); do
  curl -sf -o /dev/null http://127.0.0.1:3100/ && break
  sleep 1
done

version=$(sed -n 's/.*"@playwright\/test": "\([0-9.]*\)".*/\1/p' e2e/package.json)
rm -rf e2e/screenshots e2e/test-results e2e/a11y-report
if ! docker run --rm --ipc=host --add-host=host.docker.internal:host-gateway \
  -e ADMIN_PASSWORD="$password" -v "$PWD/e2e:/e2e" -w /e2e \
  "mcr.microsoft.com/playwright:v$version-noble" sh -c "npm ci --no-audit --no-fund >/dev/null && npx playwright test"; then
  echo "--- server log" >&2
  tail -50 "$work/server.log" >&2
  exit 1
fi
echo "Screenshots are in e2e/screenshots/."
if [ -d e2e/a11y-report ]; then
  echo "Accessibility problems on pages still listed in e2e/a11y-pending.json are in e2e/a11y-report/."
fi
