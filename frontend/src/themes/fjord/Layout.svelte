<script lang="ts">
  import { Link, page } from '@inertiajs/svelte';
  import type { Snippet } from 'svelte';
  import AdminBar from '../../lib/AdminBar.svelte';
  import Blocks from '../../lib/Blocks.svelte';
  import type { ShownBlock } from '../../lib/blocks';
  import type { CurrentUser } from '../../lib/types';

  let { children }: { children: Snippet } = $props();
  const user = $derived(page.props.user as CurrentUser | null);
  const blocks = $derived(page.props.blocks as ShownBlock[]);
  const hasSidebar = $derived(blocks.some(({ region }) => region === 'sidebar'));
</script>

<AdminBar />
<header class="fjord-header">
  <Link href="/" class="brand">{page.props.site.name}</Link>
  <Blocks {blocks} region="header" />
  {#if !user}<Link href="/user/login">Log in</Link>{/if}
</header>
<div class="columns">
  <main>
    {@render children()}
  </main>
  <!-- One column: the sidebar goes under the content. -->
  {#if hasSidebar}<aside><Blocks {blocks} region="sidebar" /></aside>{/if}
</div>
{#if blocks.some(({ region }) => region === 'footer')}
  <footer><div class="footer"><Blocks {blocks} region="footer" /></div></footer>
{/if}

<style>
  /* The site name, with the menu under it. */
  .fjord-header {
    display: grid;
    justify-items: center;
    gap: 0.5rem;
    padding: 1.5rem 1rem 1rem;
    text-align: center;
  }

  .fjord-header :global(.brand) {
    color: inherit;
    font-family: var(--heading-font);
    font-size: 1.8rem;
    text-decoration: none;
  }

  .fjord-header :global(.block) {
    max-width: none;
  }

  .fjord-header :global(.block > nav > ul) {
    justify-content: center;
  }

  .columns {
    padding-inline: 0;
  }
</style>
