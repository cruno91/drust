# Headless frontends

Rustpal can serve its own pages, or act as the backend for a separate frontend (Next.js, Astro,
SvelteKit, a mobile app and so on) through the [REST API](api.md). This page covers what a headless
setup needs beyond reading content.

## Resolving paths

Use `/api/v1/route?path=/some/path` to find out what lives at a path: content, a view, or a
redirect (`{"kind": "redirect", "url", "status"}`). Each content item includes a `meta` object with
the tags for its `<head>`.

## Previews

Set a **Preview address** on a content type, for example:

```text
https://www.example.com/preview/{token}?path={path}
```

- It must be `https://` (or `http://localhost`) and may only use `{token}` and `{path}`.
- Both are URL-encoded, and `{path}` has no leading slash.

The **Open preview** button on the content's schedule page makes a link that works for one hour
and opens that address. Your frontend then reads the newest version, drafts included, with:

```text
GET /api/v1/preview/{token}
```

This needs no access token and is never cached. Wrong, expired and stopped tokens all get the same
404. Preview tokens are left out of request logs at every log level.

## Scheduling through the API

```text
POST   /api/v1/content/{type}/{id}/schedule
DELETE /api/v1/content/{type}/{id}/schedule/{schedule}
```

The `POST` needs an `If-Match` header with the version, plus a `transition` and a `run_at` time
in RFC 3339 format with an offset. People who may change the content see its plans in the item's
`schedules` field. See [Scheduling and previews](editorial.md) for how plans behave.

## Rebuilding on change

Use [webhooks](webhooks.md) to rebuild or purge your frontend when content changes.
