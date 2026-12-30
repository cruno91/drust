# Content

## The content list

**Content** in the admin bar lists everything you're allowed to work with. It has:

- paging (50 items a page),
- a title search,
- filters for content type and workflow state.

### Bulk actions

Select several items to publish them, change their state, or delete them in one go (up to 100 at a
time). Each item is checked exactly as a single change would be. Afterwards the page tells you
what was done, what was refused, and why.

## Who sees what

You see content you may edit. You also see content you could move along the workflow: if your
role holds a transition *out of* a state, you can see content in that state. For example, a role
with the "restore" transition sees archived content, but nothing more.

This rule applies to content pages, the content list, history and the API. Views, menus and the
editor's link search still use the plain access check, so a role that holds only such a
transition won't find that content there.

## History

Every save keeps a version. The history page shows 50 versions at a time. To compare, pick an
older and a newer version: you'll see the differences in the title, the path and every field,
line by line.

## Deleting content types and vocabularies

A content type or vocabulary can be deleted from its own page, but only when nothing uses it: no
content or terms, and no field, profile field or view that refers to it. If something does, the page
tells you what. When it is deleted, its permissions are removed from every role.
