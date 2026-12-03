<script lang="ts">
  import FieldValues from './FieldValues.svelte';
  import type { ShownField } from './types';

  let { fields }: { fields: ShownField[] } = $props();
</script>

{#each fields as field}
  <section>
    {#if !['Paragraphs', 'Html'].includes(field.formatter)}<h2 class="label">{field.label}</h2>{/if}
    <FieldValues formatter={field.formatter} values={field.values} />
  </section>
{/each}
