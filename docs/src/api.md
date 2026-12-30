# REST API

The API lives under `/api/v1`. `/api/v1/openapi.json` describes it for your own content types,
caching headers included, so you can generate a client or browse it in any OpenAPI tool.

## Authentication

Published content can be read without a token. For everything else, create a token on your account
page and send it as a bearer token:

```sh
curl http://127.0.0.1:3000/api/v1/content/article

curl http://127.0.0.1:3000/api/v1/content/article \
  -H "Authorization: Bearer $TOKEN" -H "Content-Type: application/json" \
  -d '{"title": "Hello", "fields": {"body": "<p>Hi</p>"}}'
```

## Listing content

`GET /api/v1/content/{type}` takes these query parameters:

| Parameter | Example | Meaning |
|---|---|---|
| `filter[field][op]` | `filter[seats][gte]=10` | Filter by a field. Operators: `eq`, `gte`, `lte`, `contains` |
| `sort` | `sort=-created,title` | Sort by one or more fields; `-` means descending |
| `q` | `q=tide` | Full-text search, best matches first (the same search as `/search`) |
| `limit` | `limit=20` | Page size, 1 to 100. Larger values are refused with 400 |
| `page[offset]` | `page[offset]=40` | Where the page starts |
| `fields` | `fields=title,body` | Only return these fields |
| `include` | `include=tags,related.author` | Embed referenced items (see below) |

```sh
curl 'http://127.0.0.1:3000/api/v1/content/article?filter[seats][gte]=10&sort=-created&include=tags'
```

### Including referenced items

`include` embeds referenced items up to two levels deep and at most 50 items. Only items the caller
may see are embedded; the rest stay as IDs.

## Other endpoints

| Endpoint | Returns |
|---|---|
| `/api/v1/route?path=/about` | The content or view at a path, or a redirect: `{"kind": "redirect", "url", "status"}` |
| `/api/v1/menus/{id}` | A menu |
| `/api/v1/site` | Site settings |
| `/api/v1/views/{id}` | A view's results. Takes the view's exposed filters by their keys in the query |

Every content item also has a `meta` object (title, description, canonical, image, noindex) with
what the page's `<head>` would contain. See [Paths, redirects and SEO](urls.md).

## Caching

Responses to requests without a token carry an `ETag` (send `If-None-Match` to get a 304) and a
`Cache-Tag` header, which a CDN can use to purge exactly what changed.

## Limits

A response larger than 16 MB is refused with a 413 that explains why. Ask for less with `limit`,
`include` or `fields`.

## Previews and scheduling

See [Headless frontends](headless.md).
