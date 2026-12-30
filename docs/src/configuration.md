# Configuration

drust reads its settings from environment variables, or from a `.env` file in the folder it runs
in. `.env.example` lists them all with comments. For production, see also `deploy/.env.example`
and [Deploying](production.md).

A setting that is set to an empty value counts as not set.

## Core

| Variable | What it does |
|---|---|
| `DATABASE_URL` | The Postgres connection string. |
| `SITE_URL` | The public address of the site, such as `https://example.com`. Links in email and redirects are built from it, so it must be the address people really use. Without it, links only work on the computer that runs the site. |
| `SECRET_KEY` | 32 random bytes in base64 (make one with `openssl rand -base64 32`). It encrypts secrets the site has to read again: authenticator app codes, SSO client secrets and webhook signing secrets. Without it, two-factor login, single sign-on and webhooks stay off, and the status page warns. **Never change or lose it**, and keep it with your backups. |
| `BEHIND_PROXY` | Set it only when *every* request comes through a reverse proxy that sets `X-Forwarded-For` (Caddy does). It makes login limits count the visitor's address instead of the proxy's. If the program can also be reached directly, don't set it, because anyone could then fake their address. |
| `INSECURE_COOKIES` | Lets you log in over plain HTTP. For development only: never set it in production. |
| `AUTO_UPGRADE` | `off` makes the server refuse to start while the database needs an upgrade, instead of upgrading it. For setups that run `drust upgrade` as a step of their own, such as several servers. See [Upgrading](backups.md#upgrading). |
| `CONFIG_DIR` | The folder of exported setup files that `drust upgrade` imports. `--config` overrides it. |
| `SSR_URL` | Address of the page renderer for server-side rendering, such as `http://127.0.0.1:13714`. |

## Email

| Variable | What it does |
|---|---|
| `SMTP_URL` | The mail server, such as `smtps://user:password@mail.example.com:465` or `smtp://user:password@mail.example.com:587?tls=required`. A password is refused unless the connection is encrypted (or the host is `localhost`). Without it, email is written to the log instead of being sent. |
| `MAIL_FROM` | The address email comes from. |

See [Email](email.md) for how sending and retries work.

## File storage

| Variable | What it does |
|---|---|
| `MEDIA_DIR` | Folder for uploads. Defaults to `media`. |
| `STORAGE_URL` | Keep uploads in S3 or anything that speaks S3, such as `s3://my-bucket/drust`. |
| `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY` | Bucket credentials (on Amazon, an instance role works too). |
| `AWS_REGION` | The bucket's region. Cloudflare R2 wants `auto`. |
| `AWS_ENDPOINT` | For anything other than Amazon S3, such as `https://<account>.r2.cloudflarestorage.com`. |
| `AWS_ALLOW_HTTP` | `true` allows a MinIO on your own network without TLS. |

See [File storage](file-storage.md).

## Development only

| Variable | What it does |
|---|---|
| `WEBHOOKS_ALLOW_PRIVATE` | `1` lets webhooks use `http` and addresses inside your network. |
