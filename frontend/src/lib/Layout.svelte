<script lang="ts">
  import { Link, page } from '@inertiajs/svelte';
  import type { Snippet } from 'svelte';
  import type { CurrentUser } from './types';

  let { children }: { children: Snippet } = $props();
  const user = $derived(page.props.user as CurrentUser | null);
</script>

<header>
  <nav aria-label="Main">
    <Link href="/" class="brand">Rustpal</Link>
    {#if user}
      <Link href="/admin/content">Content</Link>
      {#if user.canBrowseMedia}<Link href="/admin/media">Media</Link>{/if}
      {#if user.canManageTypes}<Link href="/admin/types">Content types</Link>{/if}
      {#if user.canManageTerms}<Link href="/admin/taxonomy">Taxonomy</Link>{/if}
      {#if user.canManageViews}<Link href="/admin/views">Views</Link>{/if}
      {#if user.canManageMenus}<Link href="/admin/menus">Menus</Link>{/if}
      {#if user.canManagePeople}<Link href="/admin/people">People</Link>{/if}
      {#if user.canManagePermissions}<Link href="/admin/permissions">Permissions</Link>{/if}
    {/if}
    <span class="spacer"></span>
    {#if user}
      <span class="muted">{user.name}</span>
      <Link href="/user/logout" method="post" as="button" class="plain">Log out</Link>
    {:else}
      <Link href="/user/login">Log in</Link>
    {/if}
  </nav>
</header>
<main>
  {@render children()}
</main>
