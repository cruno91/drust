<script lang="ts">
  import { Link, page } from '@inertiajs/svelte';
  import type { Snippet } from 'svelte';
  import AdminBar from '$lib/AdminBar.svelte';
  import Blocks from '$lib/Blocks.svelte';
  import type { ShownBlock } from '$lib/blocks';
  import type { CurrentUser } from '$lib/types';
  import ModeSwitch from '$lib/ui/ModeSwitch.svelte';

  /** One narrow column, with the site name centred over the menu. */
  let { children }: { children: Snippet } = $props();
  const user = $derived(page.props.user as CurrentUser | null);
  const blocks = $derived(page.props.blocks as ShownBlock[]);
  const hasSidebar = $derived(blocks.some(({ region }) => region === 'sidebar'));
</script>

<AdminBar />
<header class="fjord-header relative grid justify-items-center gap-3 border-b px-4 pt-8 pb-5 text-center">
  <Link href="/" data-slot="site-name" class="font-display text-3xl tracking-tight">{page.props.site.name}</Link>
  <Blocks {blocks} region="header" />
  <div class="absolute top-3 right-3 flex items-center gap-1">
    <ModeSwitch />
    {#if !user}<Link href="/user/login" class="px-2 text-sm font-medium">Log in</Link>{/if}
  </div>
</header>
<div class="mx-auto max-w-(--content-width) px-4 py-10">
  <main id="main" tabindex="-1" class="outline-none">
    {@render children()}
  </main>
  <!-- One column: the sidebar goes under the content. -->
  {#if hasSidebar}<aside class="mt-12 grid gap-8 border-t pt-8 text-sm"><Blocks {blocks} region="sidebar" /></aside>{/if}
</div>
{#if blocks.some(({ region }) => region === 'footer')}
  <footer class="border-t">
    <div class="mx-auto flex max-w-(--content-width) flex-wrap justify-center gap-x-12 gap-y-6 px-4 py-8 text-sm">
      <Blocks {blocks} region="footer" />
    </div>
  </footer>
{/if}

<style>
  .fjord-header :global(.block > nav > ul) {
    display: flex;
    flex-wrap: wrap;
    justify-content: center;
    gap: 0.25rem 1.25rem;
  }
  .fjord-header :global(.block h2) {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
</style>
