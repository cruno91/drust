# Paths, redirects and SEO

## Path patterns

A content type can have a path pattern, such as `/blog/[year]/[title]`.

| Token | Becomes |
|---|---|
| `[title]` | The content's title |
| `[type]` | The content type |
| `[year]`, `[month]`, `[day]` | From the date the content was created |
| `[field:field_id]` | The first value of a text, list, number or date field |

Each part is lower-cased, with hyphens for spaces and accents removed (`Ærø café!` becomes
`aero-cafe`). If a path is already taken, a number is added (`-2`, `-3`, …).

- The content form has **Make the path from the title**.
- On the content type, **Update all paths** queues a background job that gives existing content its
  pattern path in batches. The old paths redirect to the new ones.

## Redirects

When the path of published content changes, the old path redirects (301) to the content, wherever
it lives now.

Administrators with the "Manage redirects" permission can also add redirects by hand under
**Redirects** (`/admin/config/redirects`). Redirects are kept safe:

- They can't loop or point at another redirect.
- They can't take over the path of a site page, a view or content.
- They only leave the site when an administrator enters an `https://` address.
- They're looked up last, after content, views and module pages.
- A redirect to content is only followed by visitors who may view that content. Everyone else
  gets a 404.
- Editors can't give content a path a redirect is using. People who manage redirects can, which
  replaces the redirect and is logged.

Redirects are not included in a [setup export](config-export.md).

## Sitemap and robots.txt

`/sitemap.xml` lists published content that anonymous visitors may see, with each item's last
change, using `SITE_URL`. Past 50,000 addresses it becomes an index of `/sitemap/1.xml`,
`/sitemap/2.xml` and so on.

You can leave out whole content types, or single pages ("Ask search engines to leave this page
out"). `/robots.txt` points to the sitemap. Both are cached and update when content changes.

## Tags for search engines and sharing

Every content page gets a title, description, canonical link, and Open Graph and Twitter card tags
in its `<head>`, written by the server, so they're there with or without server-side rendering.

On a content type you can choose:

- a text field to use as the description,
- an image field to use as the shared image,
- a field of the type **Search and sharing**, which gives each page its own title, description and
  a "leave out of search engines" switch.

The API returns the same information as a `meta` object on each item (see [REST API](api.md)).
