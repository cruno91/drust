# Themes

A theme is a folder in `frontend/src/themes/`. drust comes with two: **Default** and **Fjord**.

1. Create `theme.css`. It only sets CSS variables, on `:root[data-theme="<id>"]`. The variables
   you can set are the ones in `themes/default/theme.css`; anything a theme leaves out comes from
   the default theme.
2. Optionally add a `Layout.svelte` to replace the layout of public pages. Start from
   `themes/fjord/Layout.svelte`: keep `<AdminBar />`, `<main id="main" tabindex="-1">` (the skip
   link and page changes move focus there) and the "Log in" link.
3. List the theme in `themes/index.ts`.
4. Rebuild the frontend:

   ```sh
   docker compose run --rm frontend sh -c "npm run build"
   ```

5. Choose it under **Settings**. You pick one theme for the public site and one for
   administration pages.

The server writes the theme onto the `<html>` element, so the very first paint already has the
right colours.

## The variables

The names are the ones [shadcn-svelte](https://shadcn-svelte.com/docs/theming) uses, so its
components and Tailwind classes such as `bg-primary` and `text-muted-foreground` follow the theme.
Each `X-foreground` is the colour of text drawn on `X`.

| Variables | What they colour |
|---|---|
| `--background`, `--foreground` | The page, and its text |
| `--card`, `--popover` (and `-foreground`) | Cards, and menus and dialogs over the page |
| `--primary` | Main buttons, links, and selected things |
| `--secondary`, `--muted`, `--accent` | Quiet buttons, quiet backgrounds, and what a list item has under the pointer |
| `--muted-foreground` | Text that matters less, such as help under a field |
| `--destructive`, `--success`, `--warning` | Errors and deleting, success, and warnings |
| `--border` | Lines that only decorate, such as between table rows |
| `--input` | The edges of fields, checkboxes and switches |
| `--ring` | The focus ring |
| `--sidebar-*` | The administration sidebar |
| `--radius` | How round corners are |
| `--font-body`, `--font-heading` | The fonts of text and headings |
| `--content-width` | How wide public pages may get |

### Colours, light and dark

Every colour is a pair, `light-dark(<light>, <dark>)`, of hex colours such as `#a33b12`:

```css
:root[data-theme='harbour'] {
  --primary: light-dark(#0b5f8a, #7cc6ef);
  --primary-foreground: light-dark(#ffffff, #04192a);
}
```

Pages follow the system's light or dark setting. People can choose Light, Dark or System with the
button in the header; the choice is kept in a `mode` cookie, and the server writes it onto `<html>`
as `data-mode`. Tailwind's `dark:` classes follow the same choice.

### Contrast

A test checks every theme, in light and in dark, against WCAG 2.2 level AA, and `scripts/check.sh`
fails if one falls short:

- **4.5:1** for text: every `X-foreground` on `X`, `--muted-foreground` on `--background`,
  `--muted` and `--card`, and `--primary`, `--destructive`, `--success` and `--warning` on
  `--background` and `--card`, since links and messages are written in them;
- **3:1** for what controls need to be seen by: `--input` and `--ring` on `--background`, `--card`
  and `--popover`, and the sidebar's on the sidebar.

The test is `crates/web/tests/themes.rs`. Run it alone with
`cargo test -p drust-web --test themes`; it says which pair is short, and by how much.
