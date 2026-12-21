<script lang="ts">
  import { Link } from '@inertiajs/svelte';
  import { formatDay } from './date';
  import Moment from './Moment.svelte';
  import type { FieldValue } from './types';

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
  <ul class="plain">
    {#each nodes as node (node.url)}
      <li><Link href={node.url}>{node.title}</Link></li>
    {/each}
  </ul>
{:else}
  {#each values as item}
    {#if item.type === 'link'}
      <p><a href={item.value.url}>{item.value.title || item.value.url}</a></p>
    {:else if formatter === 'Paragraphs'}
      {#each String(item.value).split(/\n\s*\n/) as paragraph}
        <p class="paragraph">{paragraph}</p>
      {/each}
    {:else if formatter === 'Html'}
      <!-- The server only sends HTML that it has cleaned. -->
      <div class="prose">{@html item.value}</div>
    {:else if formatter === 'YesNo'}
      <p>{item.value ? 'Yes' : 'No'}</p>
    {:else if formatter === 'Date' && item.type === 'date'}
      <p><time datetime={item.value}>{formatDay(item.value)}</time></p>
    {:else if formatter === 'DateTime' && item.type === 'date_time'}
      <p><Moment value={item.value} /></p>
    {:else if formatter === 'Email'}
      <p><a href={`mailto:${item.value}`}>{item.value}</a></p>
    {:else}
      <p>{item.value}</p>
    {/if}
  {/each}
{/if}
