# Webhooks and events

Every save or delete of content records an event:

- `content.created`
- `content.updated`
- `content.published`
- `content.unpublished`
- `content.deleted`

Events are written to the job queue **in the same transaction** as the change, so a change that is
rolled back sends nothing. Each save queues one small job, which ends straight away if nobody
listens for that event.

There are two ways to listen: webhooks and Rust subscribers.

## Webhooks

Administrators with the `administer webhooks` permission add them at `/admin/config/webhooks`. You
choose an address, the events, and the content types.

> **Requires `SECRET_KEY`.** Signing secrets are stored encrypted. See
> [Configuration](configuration.md).

### What gets sent

- Requests are signed following the [Standard Webhooks](https://www.standardwebhooks.com)
  specification, with the `webhook-id`, `webhook-timestamp` and `webhook-signature` headers.
- The body holds no field values. Fetch the content through the [API](api.md) when you need it.
- A retry keeps the same `webhook-id`, so receivers can skip repeats.

### Delivery

- Addresses must use `https` and be on the public internet (any port is fine). For local testing,
  set `WEBHOOKS_ALLOW_PRIVATE=1`.
- Redirects aren't followed.
- Failed requests are tried again. The last 100 deliveries of each webhook are shown on its page.
- The secret is shown only once, when you create the webhook.

Webhooks are not included in a [setup export](config-export.md). Changes to webhooks aren't written
to the audit log yet.

## In Rust

A [module](modules.md) can return a `ContentSubscriber` from `Module::content_subscribers`. Each
subscriber gets its own job, so one that fails never holds up another. Events are not batched.
