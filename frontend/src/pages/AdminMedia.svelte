<script lang="ts">
  import { Link, page, router } from '@inertiajs/svelte';
  import Crop from '@lucide/svelte/icons/crop';
  import { buttonVariants } from '$lib/components/ui/button';
  import { PageHeader } from '$lib/ui';
  import MediaBrowser from '../lib/MediaBrowser.svelte';
  import type { CurrentUser } from '../lib/types';

  /** Only people who may change the styles get a link to them. */
  const stylesLink = $derived(
    (page.props.user as CurrentUser | null)?.adminLinks.some((link) => link.url === '/admin/media/styles'),
  );
</script>

<PageHeader title="Media" description="Images and documents that pages and fields can use. Choose one to edit it.">
  {#snippet actions()}
    {#if stylesLink}
      <Link href="/admin/media/styles" data-slot="button" class={buttonVariants({ variant: 'outline' })}>
        <Crop aria-hidden="true" />Image styles
      </Link>
    {/if}
  {/snippet}
</PageHeader>

<MediaBrowser onpick={(item) => router.visit(`/admin/media/${item.id}`)} />
