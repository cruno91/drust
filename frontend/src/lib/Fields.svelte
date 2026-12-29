<script lang="ts">
  import { Link } from '@inertiajs/svelte';
  import FieldValues from './FieldValues.svelte';
  import MediaView from './MediaView.svelte';
  import type { ShownField } from './types';

  let { fields }: { fields: ShownField[] } = $props();
</script>

{#each fields as field}
  <!-- Content that the visitor may not view is left out, label included. -->
  {#if field.formatter !== 'Hidden' && (field.formatter !== 'ContentLinks' || field.nodes.length)}
  <section>
    {#if !['Paragraphs', 'Html'].includes(field.formatter)}<h2 class="label">{field.label}</h2>{/if}
    {#if field.terms.length}
      <p class="row">
        {#each field.terms as term (term.url)}<Link href={term.url}>{term.name}</Link>{/each}
      </p>
    {:else if field.media.length}
      {#each field.media as item (item.id)}<MediaView {item} />{/each}
    {:else}
      <FieldValues formatter={field.formatter} values={field.values} nodes={field.nodes} />
    {/if}
  </section>
  {/if}
{/each}
