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
      {#each user.adminLinks as { label, url }}<Link href={url}>{label}</Link>{/each}
      <span class="spacer"></span>
      <Link href="/user/account">{user.name}</Link>
      <Link href="/user/logout" method="post" as="button" class="plain">Log out</Link>
    </nav>
  </div>
{/if}
