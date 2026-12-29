/** What the server tells search engines and social sites about a page. */
export interface Head {
  title: string;
  shareTitle: string;
  description: string | null;
  canonical: string;
  siteName: string;
  image: string | null;
  noindex: boolean;
}

function setTag(selector: string, create: () => HTMLElement, attribute: string, value: string | null) {
  let element = document.head.querySelector<HTMLElement>(selector);
  if (value === null || value === '') {
    element?.remove();
    return;
  }
  if (!element) {
    element = create();
    document.head.append(element);
  }
  element.setAttribute(attribute, value);
}

function meta(key: 'name' | 'property', name: string, value: string | null) {
  setTag(
    `meta[${key}="${name}"]`,
    () => {
      const element = document.createElement('meta');
      element.setAttribute(key, name);
      return element;
    },
    'content',
    value,
  );
}

/**
 * The server writes these tags into the first page. Opening another page in
 * the browser does not load a new document, so they are changed here.
 */
export function applyHead(head: Head | null) {
  if (!head) {
    for (const name of ['description', 'robots']) meta('name', name, null);
    for (const name of ['og:title', 'og:description', 'og:url', 'og:image', 'og:site_name', 'og:type']) {
      meta('property', name, null);
    }
    meta('name', 'twitter:card', null);
    document.head.querySelector('link[rel="canonical"]')?.remove();
    return;
  }
  document.title = head.title;
  meta('name', 'description', head.description);
  meta('name', 'robots', head.noindex ? 'noindex' : null);
  meta('property', 'og:title', head.shareTitle);
  meta('property', 'og:description', head.description);
  meta('property', 'og:url', head.canonical);
  meta('property', 'og:image', head.image);
  meta('property', 'og:site_name', head.siteName);
  meta('property', 'og:type', 'article');
  meta('name', 'twitter:card', head.image ? 'summary_large_image' : 'summary');
  setTag(
    'link[rel="canonical"]',
    () => {
      const element = document.createElement('link');
      element.setAttribute('rel', 'canonical');
      return element;
    },
    'href',
    head.canonical,
  );
}
