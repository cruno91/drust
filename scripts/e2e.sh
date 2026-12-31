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

site_db=drust-pg-e2e site_db_port=55448
site_ssr=drust-ssr-e2e site_ssr_port=13715
site_port=3100
# On Linux the browser's container reaches the site from outside, so CI sets
# E2E_BIND=0.0.0.0. Docker Desktop reaches the loopback address.
site_bind=${E2E_BIND:-127.0.0.1}
# shellcheck source=scripts/site.sh
. scripts/site.sh
start_site
password=$site_password

version=$(sed -n 's/.*"@playwright\/test": "\([0-9.]*\)".*/\1/p' e2e/package.json)
rm -rf e2e/screenshots e2e/test-results e2e/a11y-report
if ! docker run --rm --ipc=host --add-host=host.docker.internal:host-gateway \
  -e ADMIN_PASSWORD="$password" -v "$PWD/e2e:/e2e" -w /e2e \
  "mcr.microsoft.com/playwright:v$version-noble" sh -c "npm ci --no-audit --no-fund >/dev/null && npx playwright test"; then
  echo "--- server log" >&2
  tail -50 "$site_work/server.log" >&2
  exit 1
fi
echo "Screenshots are in e2e/screenshots/."
if [ -d e2e/a11y-report ]; then
  echo "Accessibility problems on pages still listed in e2e/a11y-pending.json are in e2e/a11y-report/."
fi
