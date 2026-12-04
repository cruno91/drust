<script lang="ts">
  import { Link, router } from '@inertiajs/svelte';
  import Field from './Field.svelte';
  import { stateNames, type Moderation } from './states';
  import type { State } from './types';

  let { id, moderation }: { id: number; moderation: Moderation } = $props();

  let note = $state('');

  const label = (state: State) => {
    if (state === 'published') return 'Publish';
    if (state === 'archived') return 'Archive';
    if (state === 'review') return 'Send for review';
    return moderation.state === 'review' ? 'Send back' : 'Bring back as a draft';
  };

  function change(state: State) {
    if (state === 'archived' && !confirm('Take this page offline?')) return;
    router.post(`/node/${id}/state`, { state, revision: moderation.revision, note });
  }
</script>

{#if moderation.live || moderation.draft || moderation.changes.length}
  <aside class="moderation" aria-label="Moderation">
    {#if moderation.live}
      <p>
        This version is not live yet. <Link href={moderation.live}>View the live page</Link>
      </p>
    {:else if moderation.draft}
      <p>
        A newer version is waiting ({stateNames[moderation.draft].toLowerCase()}).
        <Link href={`/node/${id}/draft`}>View it</Link>
      </p>
    {/if}
    {#if moderation.note}<p class="muted">Note: {moderation.note}</p>{/if}
    {#if moderation.changes.length}
      <Field label="Note for the team (optional)"><input type="text" bind:value={note} /></Field>
    {/if}
    <div class="row">
      {#each moderation.changes as state (state)}
        <button class={state === 'published' ? '' : 'secondary'} onclick={() => change(state)}>
          {label(state)}
        </button>
      {/each}
    </div>
  </aside>
{/if}
