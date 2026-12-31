<script lang="ts">
  import type { ComponentProps } from 'svelte';
  import Field from './ui/Field.svelte';

  // Kept so that pages that import $lib/Field.svelte keep working. New pages
  // import { Field } from '$lib/ui'.
  let props: ComponentProps<typeof Field> = $props();
</script>

<Field {...props} />
