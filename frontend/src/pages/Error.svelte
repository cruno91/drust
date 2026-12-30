<script lang="ts">
  import { Link, page } from '@inertiajs/svelte';
  import House from '@lucide/svelte/icons/house';
  import LogIn from '@lucide/svelte/icons/log-in';
  import SearchIcon from '@lucide/svelte/icons/search';
  import { buttonVariants } from '$lib/components/ui/button';
  import { PageHeader } from '$lib/ui';

  let { status, message }: { status: number; message: string } = $props();

  const loggedIn = $derived(!!page.props.user);
  const explanation = $derived.by(() => {
    if (status === 404) return 'The page may have moved, or the address may have a typing mistake in it.';
    if (status === 403) {
      return loggedIn ? 'Your account does not have permission to see this page.' : 'Log in to continue.';
    }
    if (status >= 500) return 'Something went wrong on our side. Try again in a moment.';
    return undefined;
  });
  // Administration addresses have no public layout around them, and no search.
  const isPublic = $derived(Array.isArray(page.props.blocks));
</script>

<div class="grid max-w-xl gap-2 py-6 sm:py-12">
  <p class="text-primary m-0 text-sm font-semibold tracking-wide">Error {status}</p>
  <PageHeader title={message} description={explanation} class="mb-4" />
  <div class="flex flex-wrap gap-3">
    {#if status === 403 && !loggedIn}
      <Link href="/user/login" data-slot="button" class={buttonVariants()}><LogIn aria-hidden="true" />Log in</Link>
      <Link href="/" data-slot="button" class={buttonVariants({ variant: 'outline' })}
        ><House aria-hidden="true" />Go to the front page</Link
      >
    {:else}
      <Link href="/" data-slot="button" class={buttonVariants()}><House aria-hidden="true" />Go to the front page</Link>
      {#if isPublic}
        <Link href="/search" data-slot="button" class={buttonVariants({ variant: 'outline' })}
          ><SearchIcon aria-hidden="true" />Search the site</Link
        >
      {/if}
    {/if}
  </div>
</div>
