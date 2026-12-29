<script lang="ts">
  import Title from './Title.svelte';

  /** The name a module page asked for, which has no Svelte file. */
  let { name }: { name: string } = $props();
</script>

<Title text="Page not available" />
<h1>This page could not be shown.</h1>
<!-- Only a development build tells what is missing. The details of a live site
     go to the browser's console, where visitors do not look. -->
{#if import.meta.env.DEV}
  <p role="alert">
    The page asks for a component called <code>{name}</code>, but there is no file
    <code>frontend/src/pages/{name}.svelte</code>. Add the file and build the frontend again, or
    change the component name in the module.
  </p>
{/if}
