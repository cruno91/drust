# Testing

`scripts/check.sh` runs the normal test suite. A few tests need outside services and are skipped by
default. This page explains how to run them.

## Browser tests

```sh
scripts/e2e.sh
```

This opens every page in a real browser, with each theme. Screenshots are saved in
`e2e/screenshots/`.

## Email

### Plain SMTP

This test sends one message over `smtp://` (no encryption, no password) and reads it back from
[Mailpit](https://mailpit.axllent.org)'s web API:

```sh
docker run -d --name drust-mailpit -p 127.0.0.1:1025:1025 -p 127.0.0.1:8025:8025 axllent/mailpit
MAILPIT_SMTP_URL=smtp://127.0.0.1:1025 MAILPIT_API_URL=http://127.0.0.1:8025 \
  cargo test -p drust-mail --test smtp -- --ignored
docker rm -f drust-mailpit
```

Without the two variables, the test uses ports 51025 and 58025.

### TLS

`crates/mail/tests/tls.rs` covers `smtps://` and `?tls=required`. Mailpit needs a certificate that
the real transport must *not* trust, so the test checks two things: that the mailer refuses it,
and that a message does arrive when the test authority is trusted for a single connection.

First make a test authority and a certificate for `localhost`:

```sh
mkdir tls && cd tls
openssl req -x509 -newkey rsa:2048 -nodes -keyout ca.key -out ca.pem -days 30 -subj "/CN=Test CA" \
  -addext "basicConstraints=critical,CA:TRUE" -addext "keyUsage=critical,keyCertSign"
openssl req -newkey rsa:2048 -nodes -keyout key.pem -out leaf.csr -subj "/CN=localhost"
printf 'subjectAltName=DNS:localhost,IP:127.0.0.1\nbasicConstraints=CA:FALSE\nextendedKeyUsage=serverAuth\n' > ext.cnf
openssl x509 -req -in leaf.csr -CA ca.pem -CAkey ca.key -CAcreateserial -out cert.pem -days 30 -extfile ext.cnf
cd ..
```

Then run Mailpit once for each kind of encryption. STARTTLS first:

```sh
docker run -d --name drust-mailpit-tls -p 127.0.0.1:51027:1025 -p 127.0.0.1:58027:8025 \
  -v "$PWD/tls:/tls:ro" -e MP_SMTP_TLS_CERT=/tls/cert.pem -e MP_SMTP_TLS_KEY=/tls/key.pem \
  -e MP_SMTP_REQUIRE_STARTTLS=true axllent/mailpit
MAILPIT_CA_FILE=$PWD/tls/ca.pem cargo test -p drust-mail --test tls -- --ignored starttls
docker rm -f drust-mailpit-tls
```

Then start it again with `MP_SMTP_REQUIRE_TLS=true` instead of `MP_SMTP_REQUIRE_STARTTLS=true`, and
run the `smtps` test the same way.

`MAILPIT_TLS_PORT` and `MAILPIT_API_URL` change the ports (51027 and 58027 by default).

## S3 storage

```sh
scripts/test-s3.sh
```

This starts a MinIO server on port 59000 (set `MINIO_PORT` to change it), runs the tests against
it, and removes it again. It uses Chainguard's MinIO image, because MinIO no longer publishes images
of its own.

## Scanning with ZAP

```sh
scripts/zap.sh
```

This scans a throwaway site with [OWASP ZAP](https://www.zaproxy.org), which looks for problems
that only show over HTTP: missing or weak headers, cookie flags, information in error pages, and
(in the active scan) injection. It starts its own database (port 55449) and page renderer (port
13716), runs the site on port 3101, and removes them afterwards, so it can run beside
`scripts/e2e.sh`. Build the frontend first, as for the browser tests. It takes about half a minute
once the program is built.

Before ZAP starts, the script signs in as the admin and adds a term, an article and a page. ZAP
then follows the [plan](https://www.zaproxy.org/docs/automate/automation-framework/) in
`.zap/scan.yaml`:

- It asks for the pages that exist (the front page, the article, the sign-in page, search, the
  sitemap, the API and others), follows their links, and imports the API's OpenAPI description.
- It does the same for the admin pages, signed in. It only reads them: it sends no forms, and the
  addresses that change something are left out.
- With `ZAP_ACTIVE=1` it also attacks the public pages and the API, which takes about five more
  minutes. CI does that only in the weekly run and when the workflow is started by hand. The admin
  pages are never attacked.

ZAP reads every response with its passive rules. The scan fails on a high-risk alert, and when an
admin page did not answer signed in (the sign-in did not work, so half the scan would be missing).
Medium and low risks only report.

The reports end up in `zap-report/`:

- `report.html`: open it in a browser. Alerts are grouped by risk, with each address, the evidence
  ZAP saw, and a link to the rule's description on zaproxy.org.
- `report.json`: the same, for scripts.
- `zap.sarif.json`: the alerts in SARIF. Code scanning only takes alerts on files in the
  repository, so CI turns each finding into one alert on `.zap/scan.yaml` that lists the paths
  it was found at (`.zap/code-scanning.jq`), and sends that to the Security tab on GitHub
  (Security, Code scanning, the `zap` category). Informational alerts stay in the reports.

In CI the reports are kept as the `zap-report` artifact of the run.

To see a single rule's alerts, search for its ID in the HTML report. An alert that is a false
positive, or that is accepted, goes into the plan with a comment saying why, and only after
review.

The ZAP image is pinned by its digest in `scripts/zap.sh`. To update it:

```sh
docker buildx imagetools inspect ghcr.io/zaproxy/zaproxy:stable
docker run --rm ghcr.io/zaproxy/zaproxy:stable zap.sh -cmd -version
```

and put the new digest and version in the script.
