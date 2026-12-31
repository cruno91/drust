<script lang="ts">
  import { router } from '@inertiajs/svelte';
  import { onMount, tick } from 'svelte';

  /**
   * Pages change without the browser loading them, so it announces nothing
   * and focus stays where it was. This puts that right:
   * - on a new page, it says the page's title (WCAG 4.1.3) and moves focus to
   *   its heading, or else the main content (2.4.3);
   * - when a form comes back with errors, it moves focus to the first field
   *   to fix, whose message is read with it (3.3.1).
   */
  let message = $state('');
  let lastPath = '';

  /** Waits until the new page is drawn and its attachments have run. */
  async function drawn() {
    await tick();
    await new Promise((done) => requestAnimationFrame(() => done(null)));
  }

  async function focusFirstInvalid() {
    await drawn();
    const invalid = document.querySelector<HTMLElement>('main [aria-invalid="true"]');
    invalid?.focus();
  }

  async function arrive() {
    const samePage = location.pathname === lastPath;
    lastPath = location.pathname;
    if (samePage) return;
    await drawn();
    const target =
      document.querySelector<HTMLElement>('main h1[data-route-focus]') ??
      document.querySelector<HTMLElement>('main h1') ??
      document.querySelector<HTMLElement>('main');
    if (target) {
      if (!target.hasAttribute('tabindex')) target.setAttribute('tabindex', '-1');
      target.dataset.routeFocus = '';
      target.focus({ preventScroll: true });
    }
    // Changing the text is what makes screen readers read it.
    message = '';
    await tick();
    message = document.title;
  }

  onMount(() => {
    lastPath = location.pathname;
    const stopNavigate = router.on('navigate', arrive);
    const stopError = router.on('error', focusFirstInvalid);
    return () => {
      stopNavigate();
      stopError();
    };
  });
</script>

<div class="sr-only" aria-live="polite" aria-atomic="true">{message}</div>
