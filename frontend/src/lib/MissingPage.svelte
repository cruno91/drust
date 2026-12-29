<script lang="ts">
  import Title from './Title.svelte';

  /** The name a module page asked for, which has no Svelte file. */
  let { name }: { name: string } = $props();
</script>

<Title text="Page not built" />
<h1>This page is not built yet</h1>
<p role="alert">
  The page asks for a component called <code>{name}</code>, but there is no file
  <code>frontend/src/pages/{name}.svelte</code>. Add the file and build the frontend again, or change
  the component name in the module.
</p>
