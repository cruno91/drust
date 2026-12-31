#!/usr/bin/env bash
# Scans a throwaway site with OWASP ZAP (the plan is .zap/scan.yaml): the
# public pages, the API from its OpenAPI description, and the admin pages
# signed in as the admin. ZAP only reads what the site sends back, unless
# ZAP_ACTIVE=1, which adds an active scan (attacks) of the public pages and the
# API. The admin pages are never attacked.
#
# It starts its own database (port 55449) and page renderer (port 13716), and
# runs the site on port 3101, so it can run beside the browser test. The
# reports end up in zap-report/. It fails on high-risk alerts, and when part
# of the scan could not be done.
#
# Build the frontend first (scripts/check.sh does).
set -euo pipefail
cd "$(dirname "$0")/.."

# ZAP 2.17.1, the "stable" tag. To update it, see "Scanning with ZAP" in docs/src/testing.md.
zap_image=ghcr.io/zaproxy/zaproxy:stable@sha256:fe2488fefce791fb4cb8588a19b0a3b055f50c66fb6fb729e0f91e3a2c9d88d8

site_db=drust-pg-zap site_db_port=55449
site_ssr=drust-ssr-zap site_ssr_port=13716
site_port=3101
# On Linux ZAP's container reaches the site from outside, so CI sets
# ZAP_BIND=0.0.0.0. Docker Desktop reaches the loopback address.
site_bind=${ZAP_BIND:-127.0.0.1}
# Cookies as in production, so ZAP checks those. Nothing here needs a browser
# to send them back over plain HTTP.
site_insecure_cookies=
# shellcheck source=scripts/site.sh
. scripts/site.sh
start_site

# ZAP prints the plan, with the admin's password and session in it. They only
# work on this site, which is gone at the end, but GitHub hides them anyway.
mask() { if [ -n "${GITHUB_ACTIONS:-}" ]; then echo "::add-mask::$1"; fi; }
mask "$site_password"

site=http://127.0.0.1:$site_port
jar=$site_work/cookies

# Sends JSON as the site's own pages do, and prints where it was sent next.
send() {
  curl -sS -f -o /dev/null -w '%{redirect_url}' -b "$jar" -c "$jar" \
    -H 'content-type: application/json' -H 'x-inertia: true' --data "$2" "$site$1"
}

# Sign in, and give ZAP something to find: a term, an article tagged with it,
# and a page.
send /user/login "{\"name\":\"admin\",\"password\":\"$site_password\"}" >/dev/null
session=$(awk '$6 == "session" { print $7 }' "$jar")
if [ -z "$session" ]; then
  echo "Could not sign in as the admin." >&2
  tail -20 "$site_work/server.log" >&2
  exit 1
fi
mask "$session"
send /admin/taxonomy/tags '{"name":"Fjords"}' >/dev/null
body='{"type":"html","value":"<p>How fjords are made, and where to see them.</p>"}'
article=$(send /node/add/article "{\"title\":\"How fjords are made\",\"state\":\"published\",\"alias\":\"\",\"auto_alias\":false,\"fields\":{\"body\":[$body],\"tags\":[{\"type\":\"ref\",\"value\":1}]}}")
send /node/add/page "{\"title\":\"About\",\"state\":\"published\",\"alias\":\"/about\",\"fields\":{\"body\":[$body]}}" >/dev/null
node=${article#"$site"}
case "$node" in
  /node/*) ;;
  *)
    echo "Could not add the article (sent to '$article')." >&2
    tail -20 "$site_work/server.log" >&2
    exit 1
    ;;
esac

active=false
if [ "${ZAP_ACTIVE:-}" = 1 ]; then active=true; fi

# ZAP does not fill in variables everywhere (not in a regex or in `enabled`),
# so the plan is filled in here. The session and password are only in the copy, which is
# removed at the end.
fill() { printf '%s' "${1//&/\\&}"; }
mkdir -p "$site_work/plan"
sed -e "s#\${ZAP_TARGET}#$(fill "$SITE_URL")#g" \
  -e "s#\${ZAP_SESSION}#$(fill "$session")#g" \
  -e "s#\${ZAP_NODE}#$(fill "$node")#g" \
  -e "s#\${ZAP_PASSWORD}#$(fill "$site_password")#g" \
  -e "s#\${ZAP_ACTIVE}#$active#g" .zap/scan.yaml >"$site_work/plan/scan.yaml"
chmod -R a+rX "$site_work/plan"

rm -rf zap-report
mkdir -p zap-report
# ZAP runs as its own user, which has to be able to write the reports.
chmod a+w zap-report
status=0
docker run --rm --add-host=host.docker.internal:host-gateway \
  -v "$site_work/plan:/zap/wrk/plan:ro" -v "$PWD/zap-report:/zap/wrk/report" \
  "$zap_image" zap.sh -cmd -config alert.maxInstances=0 -config alert.systemicLimit=1000 -autorun /zap/wrk/plan/scan.yaml || status=$?

# 1 for a high-risk alert or a job that failed, 2 for a warning, such as an
# admin page that did not answer signed in. Medium and low risks are in the
# report but do not fail.
case $status in
  0) echo "ZAP found nothing of high risk." ;;
  1) echo "ZAP found high-risk problems, or a job failed (see above)." >&2 ;;
  *) echo "ZAP could not scan everything (see the warnings above)." >&2 ;;
esac
if [ "$status" != 0 ]; then
  echo "--- server log" >&2
  tail -50 "$site_work/server.log" >&2
fi
echo "The report is zap-report/report.html."
exit "$status"
