<script lang="ts">
  import Title from '../lib/Title.svelte';
  import { Link, router } from '@inertiajs/svelte';
  import { formatDate } from '../lib/date';
  import Fields from '../lib/Fields.svelte';
  import ModerationPanel from '../lib/Moderation.svelte';
  import { stateName, type Moderation } from '../lib/states';
  import type { NodeSummary, ShownField } from '../lib/types';

  interface Props {
    node: NodeSummary;
    fields: ShownField[];
    canEdit: boolean;
    canDelete: boolean;
    canViewHistory: boolean;
    moderation: Moderation | null;
    /** Set when this page is a preview and not the real page. */
    preview?: { notice: string; problems: string[] };
  }
  let { node, fields, canEdit, canDelete, canViewHistory, moderation, preview }: Props = $props();

  function remove() {
    if (confirm(`Delete “${node.title}”? This cannot be undone.`)) {
      router.post(`/node/${node.id}/delete`);
    }
  }
</script>

<Title text={`${node.title}`} />

{#if preview}
  <div class="card" role="status">
    <strong>{preview.notice}</strong>
    {#if preview.problems.length}
      <p>Saving would not work yet:</p>
      <ul>{#each preview.problems as problem (problem)}<li>{problem}</li>{/each}</ul>
    {/if}
  </div>
{/if}
{#if moderation}<ModerationPanel id={node.id} {moderation} />{/if}
<article>
  <h1>{node.title}</h1>
  <p class="muted">
    {formatDate(node.created)}
    {#if !node.published}<strong>{moderation?.stateLabel ?? stateName(node.state)}</strong>{/if}
  </p>
  <Fields {fields} />
</article>
{#if canEdit || canDelete || canViewHistory}
  <div class="row">
    {#if canEdit}<Link href={`/node/${node.id}/edit`} class="button">Edit</Link>{/if}
    {#if canViewHistory}<Link href={`/node/${node.id}/history`}>History</Link>{/if}
    {#if canEdit}<Link href={`/node/${node.id}/schedule`}>Schedule and share</Link>{/if}
    {#if canDelete}<button class="danger" onclick={remove}>Delete</button>{/if}
  </div>
{/if}
