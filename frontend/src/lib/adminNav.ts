import Blocks from '@lucide/svelte/icons/blocks';
import ChartLine from '@lucide/svelte/icons/chart-line';
import FileText from '@lucide/svelte/icons/file-text';
import FolderTree from '@lucide/svelte/icons/folder-tree';
import GitBranch from '@lucide/svelte/icons/git-branch';
import Image from '@lucide/svelte/icons/image';
import Images from '@lucide/svelte/icons/images';
import LayoutList from '@lucide/svelte/icons/layout-list';
import Link2 from '@lucide/svelte/icons/link';
import ListTree from '@lucide/svelte/icons/list-tree';
import Logs from '@lucide/svelte/icons/logs';
import Menu from '@lucide/svelte/icons/menu';
import Settings from '@lucide/svelte/icons/settings';
import Shapes from '@lucide/svelte/icons/shapes';
import ShieldCheck from '@lucide/svelte/icons/shield-check';
import SquareDashed from '@lucide/svelte/icons/square-dashed';
import Users from '@lucide/svelte/icons/users';
import Webhook from '@lucide/svelte/icons/webhook';
import type { Component } from 'svelte';
import type { AdminLink } from './types';

type Icon = Component<{ class?: string; 'aria-hidden'?: 'true' }>;

/** Icons for the links of the built-in modules. Other links get a plain square. */
const icons: Record<string, Icon> = {
  '/admin/content': FileText,
  '/admin/media': Images,
  '/admin/types': Shapes,
  '/admin/workflows': GitBranch,
  '/admin/taxonomy': FolderTree,
  '/admin/views': LayoutList,
  '/admin/menus': Menu,
  '/admin/blocks': Blocks,
  '/admin/people': Users,
  '/admin/permissions': ShieldCheck,
  '/admin/config/redirects': Link2,
  '/admin/media/styles': Image,
  '/admin/site': Settings,
  '/admin/config/webhooks': Webhook,
  '/admin/reports/status': ChartLine,
  '/admin/reports/logs': Logs,
};

export function iconFor(url: string): Icon {
  return icons[url] ?? (url.startsWith('/admin/structure') ? ListTree : SquareDashed);
}

export interface LinkGroup {
  label: string;
  links: AdminLink[];
}

/** The links by group, in the order the server sent them. */
export function grouped(links: AdminLink[]): LinkGroup[] {
  const groups = new Map<string, AdminLink[]>();
  for (const link of links) {
    const label = link.group || 'Other';
    groups.set(label, [...(groups.get(label) ?? []), link]);
  }
  return [...groups].map(([label, links]) => ({ label, links }));
}

/** The link for the page at `path`: the one whose address starts it the most. */
export function activeLink(links: AdminLink[], path: string): string | null {
  let best: string | null = null;
  for (const { url } of links) {
    const matches = path === url || path.startsWith(url.endsWith('/') ? url : `${url}/`);
    if (matches && (!best || url.length > best.length)) best = url;
  }
  return best;
}
