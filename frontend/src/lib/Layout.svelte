<script lang="ts">
  import { Link, page } from '@inertiajs/svelte';
  import type { Snippet } from 'svelte';
  import { themes } from '../themes';
  import AdminBar from './AdminBar.svelte';
  import Blocks from './Blocks.svelte';
  import type { ShownBlock } from './blocks';
  import { applyHead, type Head } from './head';
  import type { CurrentUser } from './types';

  let { children }: { children: Snippet } = $props();
  const user = $derived(page.props.user as CurrentUser | null);
  // Administration pages have no blocks, not even an empty list.
  const blocks = $derived(page.props.blocks as ShownBlock[] | null);
  const hasSidebar = $derived(blocks?.some(({ region }) => region === 'sidebar') ?? false);
  // Only public pages can have a layout of their own.
  const Themed = $derived(blocks ? themes.find(({ id }) => id === page.props.theme)?.layout : null);

  // The server writes the tags for search engines into the first page.
  $effect(() => {
    applyHead(page.props.head as Head | null);
  });

  // The server sets the theme of the first page. Later pages can have another.
  $effect(() => {
    document.documentElement.dataset.theme = page.props.theme as string;
  });
</script>

{#if Themed}
  <Themed>{@render children()}</Themed>
{:else}
  <AdminBar />
  {#if blocks}
    <header>
      <nav aria-label="Site">
        <Link href="/" class="brand">{page.props.site.name}</Link>
        <Blocks {blocks} region="header" />
        <span class="spacer"></span>
        {#if !user}<Link href="/user/login">Log in</Link>{/if}
      </nav>
    </header>
  {/if}
  <div class="columns" class:has-sidebar={hasSidebar}>
    <main>
      {@render children()}
    </main>
    {#if blocks && hasSidebar}<aside><Blocks {blocks} region="sidebar" /></aside>{/if}
  </div>
  {#if blocks?.some(({ region }) => region === 'footer')}
    <footer><div class="footer"><Blocks {blocks} region="footer" /></div></footer>
  {/if}
{/if}
