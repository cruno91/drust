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
docker run -d --name rustpal-mailpit -p 127.0.0.1:1025:1025 -p 127.0.0.1:8025:8025 axllent/mailpit
MAILPIT_SMTP_URL=smtp://127.0.0.1:1025 MAILPIT_API_URL=http://127.0.0.1:8025 \
  cargo test -p rustpal-mail --test smtp -- --ignored
docker rm -f rustpal-mailpit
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
docker run -d --name rustpal-mailpit-tls -p 127.0.0.1:51027:1025 -p 127.0.0.1:58027:8025 \
  -v "$PWD/tls:/tls:ro" -e MP_SMTP_TLS_CERT=/tls/cert.pem -e MP_SMTP_TLS_KEY=/tls/key.pem \
  -e MP_SMTP_REQUIRE_STARTTLS=true axllent/mailpit
MAILPIT_CA_FILE=$PWD/tls/ca.pem cargo test -p rustpal-mail --test tls -- --ignored starttls
docker rm -f rustpal-mailpit-tls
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
