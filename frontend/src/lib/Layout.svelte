<script lang="ts">
  import { Link, page } from '@inertiajs/svelte';
  import type { Snippet } from 'svelte';
  import Blocks from './Blocks.svelte';
  import type { ShownBlock } from './blocks';
  import type { CurrentUser } from './types';

  let { children }: { children: Snippet } = $props();
  const user = $derived(page.props.user as CurrentUser | null);
  // Administration pages have no blocks, not even an empty list.
  const blocks = $derived(page.props.blocks as ShownBlock[] | null);
  const hasSidebar = $derived(blocks?.some(({ region }) => region === 'sidebar') ?? false);
</script>

{#if user}
  <div class="admin-bar">
    <nav aria-label="Administration">
      {#if !blocks}<Link href="/" class="brand">View site</Link>{/if}
      <Link href="/admin/content">Content</Link>
      {#if user.canBrowseMedia}<Link href="/admin/media">Media</Link>{/if}
      {#if user.canManageImageStyles}<Link href="/admin/media/styles">Image styles</Link>{/if}
      {#if user.canManageTypes}<Link href="/admin/types">Content types</Link>{/if}
      {#if user.canManageWorkflows}<Link href="/admin/workflows">Workflows</Link>{/if}
      {#if user.canManageTerms}<Link href="/admin/taxonomy">Taxonomy</Link>{/if}
      {#if user.canManageViews}<Link href="/admin/views">Views</Link>{/if}
      {#if user.canManageMenus}<Link href="/admin/menus">Menus</Link>{/if}
      {#if user.canManageBlocks}<Link href="/admin/blocks">Blocks</Link>{/if}
      {#if user.canManageSite}<Link href="/admin/site">Settings</Link>{/if}
      {#if user.canManagePeople}<Link href="/admin/people">People</Link>{/if}
      {#if user.canManagePermissions}<Link href="/admin/permissions">Permissions</Link>{/if}
      {#if user.canViewReports}<Link href="/admin/reports/status">Status</Link>
        <Link href="/admin/reports/logs">Log</Link>{/if}
      <span class="spacer"></span>
      <Link href="/user/account">{user.name}</Link>
      <Link href="/user/logout" method="post" as="button" class="plain">Log out</Link>
    </nav>
  </div>
{/if}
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
