<script lang="ts">
  import { Link } from '@inertiajs/svelte';
  import FieldValues from './FieldValues.svelte';
  import MediaView from './MediaView.svelte';
  import type { ShownField } from './types';

  /** The fields of a piece of content, each under its label, except text that speaks for itself. */
  let { fields }: { fields: ShownField[] } = $props();

  // Content that the visitor may not view is left out, label included.
  const shown = $derived(
    fields.filter(
      ({ formatter, nodes }) => formatter !== 'Hidden' && (formatter !== 'ContentLinks' || nodes.length),
    ),
  );
</script>

<div class="grid gap-8" data-fields>
  {#each shown as field, index (index)}
    <section class="grid min-w-0 gap-2">
      {#if !['Paragraphs', 'Html'].includes(field.formatter)}
        <h2 class="text-muted-foreground m-0 font-sans text-xs font-semibold tracking-wider uppercase">{field.label}</h2>
      {/if}
      {#if field.terms.length}
        <ul class="m-0 flex list-none flex-wrap gap-2 p-0">
          {#each field.terms as term (term.url)}
            <li>
              <Link
                href={term.url}
                class="text-foreground hover:bg-muted hover:border-input inline-flex min-h-8 items-center rounded-full border px-3 text-sm font-medium no-underline"
                >{term.name}</Link
              >
            </li>
          {/each}
        </ul>
      {:else if field.media.length}
        <div class="grid gap-4">
          {#each field.media as item (item.id)}<MediaView {item} />{/each}
        </div>
      {:else}
        <FieldValues formatter={field.formatter} values={field.values} nodes={field.nodes} />
      {/if}
    </section>
  {/each}
</div>
