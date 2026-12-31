# Deploying

`deploy/compose.yaml` runs a whole site on one server:

- **Postgres**, the database,
- **drust**, the program, with the frontend built in,
- **the page renderer**, for server-side rendering,
- **[Caddy](https://caddyserver.com)**, which takes the traffic and gets a TLS certificate from
  Let's Encrypt automatically.

It is separate from the `compose.yaml` at the top of the repository, which is only for
development.

## Before you start

- Point your domain's DNS at the server.
- Open ports 80 and 443.

## Set up

```sh
cp deploy/.env.example deploy/.env    # then edit it: domain, passwords, SECRET_KEY, email
alias site='docker compose -f deploy/compose.yaml --env-file deploy/.env'
site up -d --build
site run --rm drust setup admin     # asks for a password
```

> **Never commit `deploy/.env`.** It holds your database password and `SECRET_KEY`.

For the few seconds the upgrade takes on start, Caddy answers 502. This stops by itself. (The
program has no health check, because the image has no shell.)

## Settings that matter in production

| Setting | In production |
|---|---|
| `SITE_URL` | Built from `SITE_DOMAIN` by the compose file (`https://example.com`). It must be the address people really use. |
| `BEHIND_PROXY` | Set by the compose file, because all traffic comes through Caddy. Don't set it if the program can also be reached directly. |
| `SECRET_KEY` | Required. Keep it with your backups: losing it makes everything it encrypted unreadable. |
| Secure cookies | On by default, so sessions only work over HTTPS. Never set `INSECURE_COOKIES`. |
| `SMTP_URL`, `MAIL_FROM` | Without them, nobody can reset a password. See [Email](email.md). |
| Storage | The `media` volume, or S3 with `STORAGE_URL`. See [File storage](file-storage.md). |

See [Configuration](configuration.md) for every setting.

### Use HTTPS

Some pages show a secret only once, such as a new webhook's secret or new recovery codes. drust
tells the browser not to store them, and to keep them in its history only encrypted. Browsers only
encrypt on HTTPS (or on `localhost`). Over plain HTTP from any other address, the pages still
appear, but drust keeps them out of the history altogether: going back to one, or reloading it,
leads to the page the secret belongs to, without the secret. Over plain HTTP the secret also
crosses the network unencrypted, so a production site needs HTTPS.

## Security of the image

- The image is about 95 MB, has no shell, and runs as a non-root user (uid 65532).
- Only Caddy publishes ports. Postgres and the renderer aren't reachable from outside.
- Every base image in the `Dockerfile` and `deploy/compose.yaml` is pinned by digest, so rebuilding
  the same commit gives the same image.

### Updating a pinned image

1. Pull the tag and read its digest, for example
   `docker buildx imagetools inspect node:24-slim`.
2. Replace the part after `@` everywhere that image appears.
3. Build, and run the checks.

The GitHub Actions are pinned to commits in the same way, with the version in a comment.

## Next

Set up [backups](backups.md) before you put real content in.
