<script lang="ts">
  import { page } from '@inertiajs/svelte';
  import type { Snippet } from 'svelte';
  import { themes } from '../themes';
  import AdminLayout from './AdminLayout.svelte';
  import type { ShownBlock } from './blocks';
  import { applyHead, type Head } from './head';
  import SiteLayout from './SiteLayout.svelte';
  import type { CurrentUser } from './types';
  import RouteAnnouncer from './ui/RouteAnnouncer.svelte';
  import SkipLink from './ui/SkipLink.svelte';

  let { children }: { children: Snippet } = $props();
  // Administration pages have no blocks, not even an empty list.
  const blocks = $derived(page.props.blocks as ShownBlock[] | null);
  // Public pages use the theme's layout, if it has one.
  const Public = $derived(
    blocks ? (themes.find(({ id }) => id === page.props.theme)?.layout ?? SiteLayout) : null,
  );

  const user = $derived(page.props.user as CurrentUser | null);

  // The server writes the tags for search engines into the first page.
  $effect(() => {
    applyHead(page.props.head as Head | null);
  });

  // The server sets the theme of the first page. Later pages can have another.
  $effect(() => {
    document.documentElement.dataset.theme = page.props.theme as string;
  });
</script>

<SkipLink />
<RouteAnnouncer />
{#if Public}
  <Public>{@render children()}</Public>
{:else if user}
  <AdminLayout>{@render children()}</AdminLayout>
{:else}
  <!-- An administration address for someone who is not logged in, such as an error. -->
  <main id="main" tabindex="-1" class="mx-auto max-w-2xl px-4 py-12 outline-none">{@render children()}</main>
{/if}
