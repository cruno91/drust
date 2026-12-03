<script lang="ts">
  import { Link, router } from '@inertiajs/svelte';
  import { formatDate } from '../lib/date';
  import FieldValues from '../lib/FieldValues.svelte';
  import type { FieldValue, NodeSummary } from '../lib/types';

  interface Props {
    node: NodeSummary;
    fields: { label: string; formatter: string; values: FieldValue[] }[];
    canEdit: boolean;
    canDelete: boolean;
  }
  let { node, fields, canEdit, canDelete }: Props = $props();

  function remove() {
    if (confirm(`Delete “${node.title}”? This cannot be undone.`)) {
      router.post(`/node/${node.id}/delete`);
    }
  }
</script>

<svelte:head><title>{node.title} | Rustpal</title></svelte:head>

<article>
  <h1>{node.title}</h1>
  <p class="muted">
    {formatDate(node.created)}
    {#if !node.published}<strong>Unpublished</strong>{/if}
  </p>
  {#each fields as field}
    <section>
      {#if field.formatter !== 'Paragraphs'}<h2 class="label">{field.label}</h2>{/if}
      <FieldValues formatter={field.formatter} values={field.values} />
    </section>
  {/each}
</article>
{#if canEdit || canDelete}
  <div class="row">
    {#if canEdit}<Link href={`/node/${node.id}/edit`} class="button">Edit</Link>{/if}
    {#if canDelete}<button class="danger" onclick={remove}>Delete</button>{/if}
  </div>
{/if}
