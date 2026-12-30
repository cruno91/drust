# Themes

A theme is a folder in `frontend/src/themes/`.

1. Create `theme.css`. It only sets CSS variables, on `:root[data-theme="<id>"]`. The variables you
   can set are the ones at the top of `themes/default/theme.css`.
2. Optionally add a `Layout.svelte` to replace the layout of public pages.
3. List the theme in `themes/index.ts`.
4. Rebuild the frontend:

   ```sh
   docker compose run --rm frontend sh -c "npm run build"
   ```

5. Choose it under **Settings**. You pick one theme for the public site and one for
   administration pages.

The server writes the theme onto the `<html>` element, so the very first paint already has the
right colours.
