<script lang="ts">
  import type { FieldValue } from './types';

  let { formatter, values }: { formatter: string; values: FieldValue[] } = $props();
</script>

{#each values as { value }}
  {#if formatter === 'Paragraphs'}
    {#each String(value).split(/\n\s*\n/) as paragraph}
      <p class="paragraph">{paragraph}</p>
    {/each}
  {:else if formatter === 'YesNo'}
    <p>{value ? 'Yes' : 'No'}</p>
  {:else}
    <p>{value}</p>
  {/if}
{/each}
