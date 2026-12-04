export type LinkTarget =
  | { kind: 'node' | 'term'; value: number | null }
  | { kind: 'view' | 'url'; value: string | null };

export interface MenuLink {
  label: string;
  target: LinkTarget;
  children: MenuLink[];
}

export interface Menu {
  id: string;
  label: string;
  links: MenuLink[];
}

/** What links can lead to. */
export interface LinkOptions {
  nodes: { id: number; title: string }[];
  terms: { id: number; name: string }[];
  views: { id: string; name: string }[];
}

export const emptyLink = (): MenuLink => ({
  label: '',
  target: { kind: 'node', value: null },
  children: [],
});

/** Moves an item one place towards the start. */
export function moveUp<T>(items: T[], index: number) {
  const [item] = items.splice(index, 1);
  items.splice(index - 1, 0, item);
}
