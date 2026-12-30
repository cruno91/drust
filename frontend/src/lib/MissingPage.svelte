<script lang="ts">
  import { Link } from '@inertiajs/svelte';
  import { buttonVariants } from '$lib/components/ui/button';
  import { Notice, PageHeader } from '$lib/ui';

  /** The name a module page asked for, which has no Svelte file. */
  let { name }: { name: string } = $props();
</script>

<div class="grid max-w-xl gap-2 py-6 sm:py-12">
  <PageHeader
    title="This page could not be shown."
    documentTitle="Page not available"
    description="Something is missing from this site. Try again later, or go back to the front page."
    class="mb-2"
  />
  <!-- Only a development build tells what is missing. The details of a live site
       go to the browser's console, where visitors do not look. -->
  {#if import.meta.env.DEV}
    <Notice variant="error" title="For developers">
      <p>
        The page asks for a component called <code>{name}</code>, but there is no file
        <code>frontend/src/pages/{name}.svelte</code>. Add the file and build the frontend again, or
        change the component name in the module.
      </p>
    </Notice>
  {/if}
  <div class="mt-4">
    <Link href="/" data-slot="button" class={buttonVariants()}>Go to the front page</Link>
  </div>
</div>
