// Helpers for the pages that build the site's structure: content types,
// workflows, views, menus and blocks.

/** Moves an item one place up (`by` is -1) or down (1). */
export function move<T>(items: T[], index: number, by: -1 | 1) {
  const to = index + by;
  if (to < 0 || to >= items.length) return;
  const [item] = items.splice(index, 1);
  items.splice(to, 0, item);
}

/** An ID made from a name, such as `blog_post` from “Blog post”. */
export function machineName(name: string): string {
  return name
    .normalize('NFKD')
    .replace(/[\u0300-\u036f]/g, '')
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '_')
    .replace(/^_+|_+$/g, '')
    .slice(0, 64);
}

/**
 * Whether an ID still follows its name, so that changing the name may change
 * it too. Once someone types an ID of their own, it stays.
 */
export const followsName = (id: string, name: string) => id === '' || id === machineName(name);

let region: HTMLElement | undefined;

/** Makes sure the polite live region exists, so that its first message is read. */
export function prepareAnnouncer() {
  if (typeof document === 'undefined' || region?.isConnected) return;
  region = document.createElement('div');
  region.setAttribute('aria-live', 'polite');
  region.setAttribute('aria-atomic', 'true');
  region.className = 'sr-only';
  document.body.append(region);
}

/** Says something to screen readers when they are next free (WCAG 4.1.3). */
export function announce(text: string) {
  prepareAnnouncer();
  const target = region;
  if (!target) return;
  target.textContent = '';
  setTimeout(() => (target.textContent = text), 100);
}
