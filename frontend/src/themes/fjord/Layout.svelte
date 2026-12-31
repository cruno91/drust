<script lang="ts">
  import { Link, page, router } from '@inertiajs/svelte';
  import MenuIcon from '@lucide/svelte/icons/menu';
  import { onMount, type Snippet } from 'svelte';
  import { Button } from '$lib/components/ui/button';
  import * as Sheet from '$lib/components/ui/sheet';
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
  const hasHeader = $derived(blocks.some(({ region }) => region === 'header'));
  // On phones the header's blocks are in a menu that slides in, closed again on the next page.
  let menuOpen = $state(false);
  onMount(() => router.on('navigate', () => (menuOpen = false)));
</script>

<AdminBar />
<header class="fjord-header relative grid justify-items-center gap-3 border-b px-4 pt-8 pb-5 text-center">
  <Link href="/" data-slot="site-name" class="font-display text-3xl tracking-tight">{page.props.site.name}</Link>
  <div class="hidden md:block"><Blocks {blocks} region="header" /></div>
  <div class="absolute top-3 right-3 flex items-center gap-1">
    <ModeSwitch />
    {#if !user}<Link href="/user/login" class="px-2 text-sm font-medium">Log in</Link>{/if}
    {#if hasHeader}
      <Sheet.Root bind:open={menuOpen}>
        <Sheet.Trigger>
          {#snippet child({ props })}
            <Button {...props} variant="ghost" size="icon" class="md:hidden" aria-label="Menu">
              <MenuIcon aria-hidden="true" />
            </Button>
          {/snippet}
        </Sheet.Trigger>
        <Sheet.Content side="right" class="w-72 gap-6 overflow-y-auto p-6 pt-14 text-left">
          <Sheet.Title class="sr-only">Site menu</Sheet.Title>
          <Blocks {blocks} region="header" stacked />
        </Sheet.Content>
      </Sheet.Root>
    {/if}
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
  /* The row of links in the header is centred under the site's name. */
  .fjord-header :global(.block > nav > ul) {
    justify-content: center;
  }
</style>
