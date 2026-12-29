<script lang="ts">
  import { Link } from '@inertiajs/svelte';
  import { stateName } from '../lib/states';
  import Title from '../lib/Title.svelte';
  import type { NodeSummary, State } from '../lib/types';

  interface Item extends NodeSummary {
    /** State of a newer version that is waiting. */
    draft: State | null;
    canEdit: boolean;
  }
  /** `state` is the state that the list is limited to, if any. `states` are all that exist. */
  interface Props {
    nodes: Item[];
    state: State | null;
    states: { id: State; label: string }[];
    notice: string | null;
  }
  let { nodes, state, states, notice }: Props = $props();
  const label = (id: State) => states.find((known) => known.id === id)?.label ?? stateName(id);
</script>

<Title text="Content" />

{#if notice}<p class="moderation" role="status">{notice}</p>{/if}

<div class="row">
  <h1>Content</h1>
  <span class="spacer"></span>
  <Link href="/node/add" class="button">Add content</Link>
</div>
<nav class="row" aria-label="Show">
  <Link href="/admin/content" aria-current={state ? undefined : 'page'}>All</Link>
  {#each states as known (known.id)}
    {#if known.id !== 'published'}
      <Link
        href={`/admin/content?state=${known.id}`}
        aria-current={state === known.id ? 'page' : undefined}
      >
        {known.label}
      </Link>
    {/if}
  {/each}
</nav>
{#if nodes.length}
  <div class="scroll">
    <table>
      <thead><tr><th>Title</th><th>Type</th><th>Status</th><th></th></tr></thead>
      <tbody>
        {#each nodes as node (node.id)}
          <tr>
            <td><Link href={node.draft ? `/node/${node.id}/draft` : node.url}>{node.title}</Link></td>
            <td>{node.type}</td>
            <td>
              {label(node.state)}{node.draft
                ? `, newer version: ${label(node.draft).toLowerCase()}`
                : ''}
            </td>
            <td>{#if node.canEdit}<Link href={`/node/${node.id}/edit`}>Edit</Link>{/if}</td>
          </tr>
        {/each}
      </tbody>
    </table>
  </div>
{:else}
  <p class="muted">
    {state ? `Nothing is in the state “${label(state)}”.` : 'There is no content you can edit yet.'}
  </p>
{/if}
