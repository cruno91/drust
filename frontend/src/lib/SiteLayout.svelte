<script lang="ts">
  import { Link, page, router } from '@inertiajs/svelte';
  import MenuIcon from '@lucide/svelte/icons/menu';
  import { onMount, type Snippet } from 'svelte';
  import { Button } from '$lib/components/ui/button';
  import * as Sheet from '$lib/components/ui/sheet';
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
  const hasHeader = $derived(blocks.some(({ region }) => region === 'header'));
  // On phones the header's blocks are in a menu that slides in. A link in it
  // goes to another page without a reload, so close the menu then.
  let menuOpen = $state(false);
  onMount(() => router.on('navigate', () => (menuOpen = false)));
</script>

<AdminBar />
<header class="bg-background/95 sticky top-0 z-10 border-b backdrop-blur">
  <div class="mx-auto flex max-w-(--content-width) flex-wrap items-center gap-x-6 gap-y-2 px-4 py-3">
    <Link href="/" data-slot="site-name" class="font-display text-lg font-bold tracking-tight">
      {page.props.site.name}
    </Link>
    <div class="hidden min-w-0 flex-1 md:block"><Blocks {blocks} region="header" /></div>
    <span class="flex-1 md:hidden"></span>
    <div class="flex items-center gap-1">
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
          <Sheet.Content side="right" class="w-72 gap-6 overflow-y-auto p-6 pt-14">
            <Sheet.Title class="sr-only">Site menu</Sheet.Title>
            <Blocks {blocks} region="header" stacked />
          </Sheet.Content>
        </Sheet.Root>
      {/if}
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

