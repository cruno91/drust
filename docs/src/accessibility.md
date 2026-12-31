# Accessibility

drust's administration pages and its themes aim to meet
[WCAG 2.2](https://www.w3.org/TR/WCAG22/) at level AA. This page says what is built in, how it is
tested, and what a person still has to check, because no automatic test can prove all of WCAG.

## What every page has

- A **skip link**, the first thing Tab reaches, that goes straight to the content.
- **Landmarks**: a header, `<nav>` regions with names, `<main id="main">` and a footer.
- **Page changes are announced.** Pages change without the browser loading them, so drust says
  the new page's title through a live region and moves focus to its heading. When a form comes back
  with errors, focus goes to the first field to fix instead.
- **A visible focus ring** with at least 3:1 contrast on every control, never hidden under the
  sticky header.
- **Colours that are tested**: text has at least 4.5:1 contrast and the edges of controls at least
  3:1, in every theme, light and dark (see [Themes](themes.md#contrast)).
- **Targets of at least 24 by 24 pixels**, or the space around them.
- **Pages that work at 320 pixels wide** and at 200% zoom without scrolling sideways, and with
  wider text spacing.
- **Light, dark or the system's setting**, as each person chooses, and no animation for people who
  ask their system for less motion.

## Forms

Use `Field` from `$lib/ui` around every control. It ties the label, the help text and the error
to the control, and marks the control invalid when there is an error:

```svelte
<script lang="ts">
  import { Input } from '$lib/components/ui/input';
  import { Field } from '$lib/ui';
</script>

<Field label="Email address" description="We send the receipt here." error={form.errors.email} required>
  {#snippet children(props)}
    <Input {...props} type="email" autocomplete="email" bind:value={form.email} />
  {/snippet}
</Field>
```

- Group radios and checkboxes in a `Fieldset`, whose legend names the group.
- Put messages about the whole form in a `Notice` with `variant="error"`; it interrupts screen
  readers. Other notices wait their turn, and none disappear by themselves.
- Ask before deleting with `ConfirmDialog`, not `confirm()`, and ask for text in a `Dialog`, not
  `prompt()`.
- Give every account field its `autocomplete` value, never block pasting, and use
  `autocomplete="one-time-code"` and `inputmode="numeric"` for codes (WCAG 3.3.8). For a password,
  use `$lib/PasswordField.svelte`, which adds a "Show password" button after the field.
- Never ask for something the form already has (3.3.7).
- Order things with fields or buttons, never only by dragging (2.5.7). `$lib/MoveButtons.svelte`
  draws "Move … up" and "Move … down", keeps focus on the button, and announces the new place.

## Tests

- `cargo test -p drust-web --test themes`: the contrast of every theme.
- `scripts/e2e.sh` runs [axe](https://github.com/dequelabs/axe-core) on every page it opens, with
  the rules of WCAG 2.0, 2.1 and 2.2 at levels A and AA, in both themes, in light mode on a desktop
  and in dark mode at 320 pixels. `e2e/a11y.spec.ts` checks what axe cannot see on a still page:
  the skip link, the phone menu, focus and announcements after a page change, focus after a form
  error, the colour mode, and text spacing.

  Pages listed in `e2e/a11y-pending.json` still have their problems written to `e2e/a11y-report/`,
  but they don't fail the test. The list is only for the time while pages are being rebuilt, and
  should be empty.

## Checking by hand

Automatic tests find only part of what WCAG asks. Before a release, a person goes through these with
VoiceOver (Safari on a Mac, or an iPhone) and with the browser zoomed to 200%:

1. Log in with two-factor login, from a recovery code too.
2. Add an article with an image from the media library, then edit it and schedule a change.
3. Filter the content list, choose several items, and publish them together.
4. Change a role's permissions.
5. Add a field to a content type, and reorder the fields.
6. On a phone, open the menu, go to a page, and close it again.

For each, check that:

- every control says what it is and what state it is in;
- the reading order follows the order on screen;
- errors are read out and say how to fix them;
- nothing is cut off or overlaps at 200% zoom;
- nothing needs a mouse.
