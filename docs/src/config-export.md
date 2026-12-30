# Moving a site's setup

You can copy a site's setup to another site as plain files, for example from development to
production. This works like Drupal's configuration management.

**Included:** content types, taxonomy vocabularies, views, menus, blocks, settings, account
settings, roles, image styles, themes and workflows.

**Not included:** content, users, uploads, redirects, webhooks and SSO providers.

```sh
cargo run -- export config/
cargo run -- import config/ --dry-run   # shows what would change
cargo run -- import config/             # asks first; --yes skips the question
```

> **Import makes the site match the files exactly.** Anything that isn't in the files is deleted.
> Always run `--dry-run` first.

## Exports from older versions

Files exported by older versions of Rustpal are still accepted. Newer exports include an
`export.json` that records the format.

**Without `export.json`** (from before image styles, account settings and themes were exported):

- the site keeps any image styles, account settings and themes the files don't mention, and
  `--dry-run` says so;
- permissions to publish and archive are turned into the editorial workflow's transitions, the
  same way the upgrade that added workflows did.

**With `export.json`**, image styles and account settings are exact: no image styles in the files
deletes them all, and no account settings resets them to the defaults. `--dry-run` warns before
image styles are deleted.

**Workflows are the exception, whatever the format:**

- files with no workflow at all leave the site's workflows alone;
- files with at least one workflow make the site's workflows match, but refuse to delete a
  workflow that a content type still uses.
