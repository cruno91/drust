# Email

Rustpal sends email to confirm addresses, reset passwords and tell people their password changed.

Set `SMTP_URL` and `MAIL_FROM` (see [Configuration](configuration.md)). Without `SMTP_URL`, every
message is written to the log in full, links included. That's handy while developing but must never
be used in production.

## Delivery and retries

Email goes out through background jobs:

- If the mail server refuses a message, it's retried up to five times, waiting longer each time.
- A message that never gets through shows up as a failed job on the **status page**, with the
  recipient, the subject and the error.
- To resend a failed message, repeat the action that caused it, for example by asking for a new
  reset link.

## Privacy of one-time links

Messages contain one-time links, so their text is kept only as long as needed:

- the job is deleted as soon as the mail server accepts the message;
- after the last failed attempt the text is removed, leaving only the recipient, subject and error.

Until Postgres vacuums its files, and in any backups taken meanwhile, the link can still be found in
the database files.

## Testing with a real mail server

See [Testing](testing.md#email) to run the tests against
[Mailpit](https://mailpit.axllent.org).
