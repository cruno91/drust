<script lang="ts">
  import { Link } from '@inertiajs/svelte';
  import { buttonVariants } from '$lib/components/ui/button';
  import { PageHeader } from '$lib/ui';

  /** A page that only tells the person something, such as to look for an email. */
  interface Props {
    heading: string;
    message: string;
    link: { url: string; label: string } | null;
  }
  let { heading, message, link }: Props = $props();
</script>

<div class="grid max-w-xl gap-2 py-6 sm:py-12">
  <PageHeader title={heading} class="mb-2" />
  <p class="m-0 text-lg leading-relaxed">{message}</p>
  <div class="mt-6 flex flex-wrap gap-3">
    {#if link}
      <Link href={link.url} data-slot="button" class={buttonVariants()}>{link.label}</Link>
    {/if}
    {#if link?.url !== '/'}
      <Link href="/" data-slot="button" class={buttonVariants({ variant: link ? 'ghost' : 'default' })}
        >Go to the front page</Link
      >
    {/if}
  </div>
</div>
