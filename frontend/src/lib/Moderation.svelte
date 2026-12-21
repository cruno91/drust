<script lang="ts">
  import { Link, router } from '@inertiajs/svelte';
  import Field from './Field.svelte';
  import { stateName, type Moderation } from './states';
  import type { State } from './types';

  let { id, moderation }: { id: number; moderation: Moderation } = $props();

  let note = $state('');

  function change(state: State) {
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
        A newer version is waiting ({(moderation.draftLabel ?? stateName(moderation.draft)).toLowerCase()}).
        <Link href={`/node/${id}/draft`}>View it</Link>
      </p>
    {/if}
    {#if moderation.note}<p class="muted">Note: {moderation.note}</p>{/if}
    {#if moderation.changes.length}
      <Field label="Note for the team (optional)"><input type="text" bind:value={note} /></Field>
    {/if}
    <div class="row">
      {#each moderation.changes as change_ (change_.state)}
        <button class={change_.published ? '' : 'secondary'} onclick={() => change(change_.state)}>
          {change_.label}
        </button>
      {/each}
    </div>
  </aside>
{/if}
