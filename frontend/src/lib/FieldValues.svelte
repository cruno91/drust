<script lang="ts">
  import { Link } from '@inertiajs/svelte';
  import { formatDay } from './date';
  import Moment from './Moment.svelte';
  import type { FieldValue } from './types';

  /** The values of one field, the way its formatter shows them. */
  let {
    formatter,
    values,
    nodes = [],
  }: {
    formatter: string;
    values: FieldValue[];
    nodes?: { title: string; url: string }[];
  } = $props();
</script>

{#if formatter === 'ContentLinks'}
  <ul class="m-0 grid list-none gap-1.5 p-0">
    {#each nodes as node (node.url)}
      <li><Link href={node.url}>{node.title}</Link></li>
    {/each}
  </ul>
{:else}
  {#each values as item, index (index)}
    {#if item.type === 'link'}
      <p class="m-0"><a href={item.value.url}>{item.value.title || item.value.url}</a></p>
    {:else if formatter === 'Paragraphs'}
      <div class="prose">
        {#each String(item.value).split(/\n\s*\n/) as paragraph, number (number)}
          <p class="whitespace-pre-line">{paragraph}</p>
        {/each}
      </div>
    {:else if formatter === 'Html'}
      <!-- The server only sends HTML that it has cleaned. -->
      <!-- eslint-disable-next-line svelte/no-at-html-tags -->
      <div class="prose">{@html item.value}</div>
    {:else if formatter === 'YesNo'}
      <p class="m-0">{item.value ? 'Yes' : 'No'}</p>
    {:else if formatter === 'Date' && item.type === 'date'}
      <p class="m-0"><time datetime={item.value}>{formatDay(item.value)}</time></p>
    {:else if formatter === 'DateTime' && item.type === 'date_time'}
      <p class="m-0"><Moment value={item.value} /></p>
    {:else if formatter === 'Email'}
      <p class="m-0"><a href={`mailto:${item.value}`}>{item.value}</a></p>
    {:else}
      <p class="m-0">{item.value}</p>
    {/if}
  {/each}
{/if}
