<script lang="ts">
  import { Link, page } from '@inertiajs/svelte';
  import type { CurrentUser } from './types';

  const user = $derived(page.props.user as CurrentUser | null);
  // Administration pages have no blocks, not even an empty list.
  const isPublic = $derived(!!page.props.blocks);
</script>

{#if user}
  <div class="admin-bar">
    <nav aria-label="Administration">
      {#if !isPublic}<Link href="/" class="brand">View site</Link>{/if}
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
