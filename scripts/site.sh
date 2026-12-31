# shellcheck shell=bash
# The site_* settings are set by the script that sources this.
# shellcheck disable=SC2154
# Starts a throwaway site: its own database and page renderer in Docker, and
# the program, with an admin whose password is new each time. The browser test
# (e2e.sh) and the ZAP scan (zap.sh) use it. The site's own database is never
# used, and everything is removed when the script that sourced this ends.
#
# Source it from the root of the checkout, set these, then call start_site:
#   site_db, site_db_port     the database's container name and port
#   site_ssr, site_ssr_port   the renderer's container name and port
#   site_port                 the port the site listens on
#   site_bind                 the address it listens on (default 127.0.0.1)
#   site_insecure_cookies     empty to mark cookies Secure, as in production
#                             (default 1: browsers only send those over HTTPS)
# Afterwards $site_password is the admin's password and $site_work a folder
# that is removed at the end, with the site's log in server.log.
#
# Build the frontend first (scripts/check.sh does).

site_work=$(mktemp -d)
site_server=

stop_site() {
  if [ -n "$site_server" ]; then
    kill "$site_server" 2>/dev/null || true
    wait "$site_server" 2>/dev/null || true
  fi
  docker rm -f "$site_db" "$site_ssr" >/dev/null 2>&1 || true
  rm -rf "$site_work"
}
trap stop_site EXIT

start_site() {
  if [ ! -f frontend/dist/ssr/ssr.js ]; then
    echo "Build the frontend first: scripts/check.sh" >&2
    exit 1
  fi

  docker rm -f "$site_db" "$site_ssr" >/dev/null 2>&1 || true
  # postgres:18 and node:24 are not pinned by digest on purpose: Dependabot
  # cannot update digests inside shell scripts, so they would go stale.
  docker run -d --name "$site_db" -e POSTGRES_USER=drust -e POSTGRES_PASSWORD=drust \
    -e POSTGRES_DB=drust -p "127.0.0.1:$site_db_port:5432" postgres:18 >/dev/null
  docker run -d --name "$site_ssr" -p "127.0.0.1:$site_ssr_port:13714" \
    -v "$PWD/frontend/dist/ssr:/app:ro" node:24 node /app/ssr.js >/dev/null
  until docker exec "$site_db" pg_isready -U drust -d drust >/dev/null 2>&1; do sleep 1; done
  sleep 2

  # These win over .env, so the site's own database is never touched.
  export DATABASE_URL="postgres://drust:drust@127.0.0.1:$site_db_port/drust"
  export ADDRESS="${site_bind:-127.0.0.1}:$site_port"
  # Containers (the browser, ZAP) reach the site by this name.
  export SITE_URL="http://host.docker.internal:$site_port"
  export INSECURE_COOKIES=${site_insecure_cookies-1}
  export MEDIA_DIR="$site_work/media"
  export SSR_URL="http://127.0.0.1:$site_ssr_port"
  # Two-factor login and single sign-on need it.
  SECRET_KEY=$(openssl rand -base64 32)
  export SECRET_KEY
  mkdir -p "$MEDIA_DIR"

  SQLX_OFFLINE=true cargo build -q -p drust
  site_password=$(openssl rand -hex 12)
  echo "$site_password" | target/debug/drust setup admin >/dev/null 2>&1

  target/debug/drust >"$site_work/server.log" 2>&1 &
  site_server=$!
  for _ in $(seq 1 30); do
    curl -sf -o /dev/null "http://127.0.0.1:$site_port/" && break
    sleep 1
  done
}
