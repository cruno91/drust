/**
 * Pages that show a secret once ask Inertia to encrypt them in the browser's
 * history (`encryptHistory`). That needs the Web Crypto API, which browsers
 * only offer in a secure context: HTTPS, or localhost. Elsewhere, Inertia
 * cannot encrypt, and the page would never be shown.
 *
 * On such an origin these pages are not encrypted but kept out of the history
 * altogether: the history entry keeps its address and scroll position, but not
 * the page. Going back to it fetches the address again, as it does in a secure
 * context once the key is thrown away. In a secure context nothing changes.
 */

import { createInertiaApp, router } from '@inertiajs/svelte';

/** A page as Inertia gets it from the server. */
type Page = NonNullable<NonNullable<Parameters<typeof createInertiaApp>[0]>['page']>;

/** Set on a page that must not be written to the history. */
const MARK = 'drustKeepOutOfHistory';

type PageObject = { encryptHistory?: boolean; [MARK]?: boolean };

/** Whether the browser can encrypt the history. */
function canEncrypt(): boolean {
  return typeof window === 'undefined' || window.isSecureContext;
}

/**
 * Lets a page that asks for encrypted history be shown where the browser
 * cannot encrypt, and marks it to be kept out of the history. Says whether it
 * changed the page.
 */
export function keepOutOfHistory(page: PageObject | null | undefined): boolean {
  if (!page?.encryptHistory || canEncrypt()) return false;
  page.encryptHistory = false;
  page[MARK] = true;
  return true;
}

/** The state without the page, if the page is marked. */
function withoutSecret(state: unknown): unknown {
  if (typeof state !== 'object' || state === null || !('page' in state)) return state;
  const page = (state as { page?: PageObject }).page;
  if (!page?.[MARK]) return state;
  const { page: _secret, ...rest } = state as Record<string, unknown>;
  return rest;
}

/**
 * Puts the address of the page that is shown in the address bar, if it is not
 * there. Going back to an entry whose page cannot be read (kept out of the
 * history, or encrypted with a key that is gone) makes Inertia fetch its
 * address again. The address of a secret leads elsewhere, to the page the
 * secret belongs to, and if that is the page that Inertia wrote last, Inertia
 * 3.11 writes nothing, so the address bar would keep the secret's address.
 */
function showAddress(page: { url: string }): void {
  const shown = new URL(window.location.href);
  const wanted = new URL(page.url, shown);
  if (wanted.pathname === shown.pathname && wanted.search === shown.search) return;
  window.history.replaceState(window.history.state, '', wanted.href);
}

/**
 * Keeps marked pages out of the history, on origins that cannot encrypt it,
 * and the address bar in step with the page. Call once, in the browser, before
 * the app starts. Inertia writes the page to `history.state` itself, so its
 * writes are filtered where they happen.
 */
export function protectHistory(): void {
  if (typeof window === 'undefined') return;
  router.on('success', (event) => showAddress(event.detail.page));
  if (canEncrypt()) return;
  const { pushState, replaceState } = window.history;
  window.history.pushState = function (state, unused, url) {
    pushState.call(this, withoutSecret(state), unused, url);
  };
  window.history.replaceState = function (state, unused, url) {
    replaceState.call(this, withoutSecret(state), unused, url);
  };
  // Runs for every answer from the server, just before Inertia shows it.
  router.on('beforeUpdate', (event) => {
    keepOutOfHistory(event.detail.page);
  });
}

/**
 * The first page, from the document, if it has to be changed before Inertia
 * reads it; otherwise nothing, and Inertia reads the document itself.
 */
export function firstPage(id = 'app'): Page | undefined {
  if (canEncrypt()) return undefined;
  const data = document.querySelector(`script[data-page="${id}"][type="application/json"]`)?.textContent;
  if (!data) return undefined;
  const page = JSON.parse(data) as Page & PageObject;
  return keepOutOfHistory(page) ? page : undefined;
}
