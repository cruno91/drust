<script lang="ts">
  import { Link, page } from '@inertiajs/svelte';
  import type { Snippet } from 'svelte';
  import ModeSwitch from '$lib/ui/ModeSwitch.svelte';
  import AdminBar from './AdminBar.svelte';
  import Blocks from './Blocks.svelte';
  import type { ShownBlock } from './blocks';
  import type { CurrentUser } from './types';

  /** Public pages in the default theme: a header, the content with an optional sidebar, a footer. */
  let { children }: { children: Snippet } = $props();
  const user = $derived(page.props.user as CurrentUser | null);
  const blocks = $derived(page.props.blocks as ShownBlock[]);
  const hasSidebar = $derived(blocks.some(({ region }) => region === 'sidebar'));
  const hasFooter = $derived(blocks.some(({ region }) => region === 'footer'));
</script>

<AdminBar />
<header class="bg-background/95 sticky top-0 z-10 border-b backdrop-blur">
  <div class="mx-auto flex max-w-(--content-width) flex-wrap items-center gap-x-6 gap-y-2 px-4 py-3">
    <Link href="/" data-slot="site-name" class="font-display text-lg font-bold tracking-tight">
      {page.props.site.name}
    </Link>
    <div class="site-header-blocks min-w-0 flex-1"><Blocks {blocks} region="header" /></div>
    <div class="flex items-center gap-1">
      <ModeSwitch />
      {#if !user}<Link href="/user/login" class="px-2 text-sm font-medium">Log in</Link>{/if}
    </div>
  </div>
</header>
<div
  class="mx-auto grid max-w-(--content-width) gap-10 px-4 py-8 md:py-12"
  class:md:grid-cols-[minmax(0,1fr)_16rem]={hasSidebar}
>
  <main id="main" tabindex="-1" class="min-w-0 outline-none">
    {@render children()}
  </main>
  {#if hasSidebar}
    <aside class="grid content-start gap-8 text-sm"><Blocks {blocks} region="sidebar" /></aside>
  {/if}
</div>
{#if hasFooter}
  <footer class="bg-muted/40 border-t">
    <div class="mx-auto flex max-w-(--content-width) flex-wrap gap-x-12 gap-y-6 px-4 py-8 text-sm">
      <Blocks {blocks} region="footer" />
    </div>
  </footer>
{/if}

<style>
  /* The main menu sits in the header as a row of links. */
  .site-header-blocks :global(.block > nav > ul) {
    display: flex;
    flex-wrap: wrap;
    gap: 0.25rem 1.25rem;
  }
  .site-header-blocks :global(.block h2) {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
</style>
