<script lang="ts">
  import Title from '../lib/Title.svelte';
  import { Link } from '@inertiajs/svelte';
  import type { NodeSummary, RevisionSummary } from '../lib/types';

  interface Line {
    kind: 'same' | 'added' | 'removed';
    text: string;
  }
  interface Difference {
    name: string;
    label: string;
    changed: boolean;
    lines: Line[];
  }
  interface Props {
    node: NodeSummary;
    from: RevisionSummary;
    to: RevisionSummary;
    diffs: Difference[];
  }
  let { node, from, to, diffs }: Props = $props();

  const when = (revision: RevisionSummary) =>
    `${new Date(revision.created * 1000).toLocaleString()} by ${revision.author ?? 'unknown'}`;
  const changed = $derived(diffs.filter((diff) => diff.changed));
  let all = $state(false);
  const shown = $derived(all ? diffs : changed);
  const mark = { same: '', added: '+ ', removed: '− ' };
  const word = { same: '', added: 'Added: ', removed: 'Removed: ' };
</script>

<Title text={`Compare versions of ${node.title}`} />

<p><Link href={`/node/${node.id}/history`}>History</Link></p>
<h1>Compare versions</h1>
<p class="muted">Older: {when(from)}. Newer: {when(to)}.</p>
{#if !changed.length}
  <p>These two versions have the same title, path and content.</p>
{/if}
<label class="check">
  <input type="checkbox" bind:checked={all} />
  Show what did not change too
</label>
{#each shown as diff (diff.name)}
  <section class="card">
    <h2>{diff.label}</h2>
    {#if diff.lines.length === 0}
      <p class="muted">Empty in both versions.</p>
    {:else}
      <ul class="plain diff">
        {#each diff.lines as line, index (index)}
          <li class={line.kind}>
            <span class="visually-hidden">{word[line.kind]}</span><span aria-hidden="true"
              >{mark[line.kind]}</span
            >{line.text}
          </li>
        {/each}
      </ul>
    {/if}
  </section>
{/each}

<style>
  .diff li {
    white-space: pre-wrap;
    padding: 0.1rem 0.5rem;
  }
  .added {
    background: color-mix(in srgb, #2e9e5b 22%, transparent);
  }
  .removed {
    background: color-mix(in srgb, #d14343 22%, transparent);
    text-decoration: line-through;
  }
  .visually-hidden {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
  }
</style>
