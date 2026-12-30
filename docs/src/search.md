# Search

## The search page

Published content can be searched at `/search`. Visitors need the permission to view content.

The index holds only the **live version of published content**:

- the title (weighted highest),
- text fields and list labels,
- term names.

Drafts, unpublished content and drafts waiting beside a live page are never indexed. So everyone,
administrators included, sees the same results and counts.

The index updates whenever content is saved. A full rebuild runs as the background job
`search.reindex`, which is queued automatically after a migration or an import, and when a term,
content type or the search language changes. The status page shows how much published content can
be found.

## Search language

Under **Settings → Language of search**:

- `simple` matches exact words,
- `english` also matches word forms, so "run" finds "running".

## Search in views

Views can have filters visitors fill in: words, a term, a field value, or a range of dates or
numbers. The values go in the address, such as `/news?q=tide&day_from=2026-01-01`.

- An invalid value is ignored.
- Pages that depend on typed words aren't cached.
- A view with a words filter can sort by **best match**.
- Words that can't be searched for (only symbols, or only very common words) don't filter anything.

## A note on the `/search` path

`/search` belongs to the site itself. If content or a view already used that path before an
upgrade, it is now hidden (the server logs a warning at start), and new content and views can't use
it.
