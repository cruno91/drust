<script lang="ts">
  import { Link, router } from '@inertiajs/svelte';
  import ClipboardCheck from '@lucide/svelte/icons/clipboard-check';
  import { Badge } from '$lib/components/ui/badge';
  import { Button } from '$lib/components/ui/button';
  import { Input } from '$lib/components/ui/input';
  import { Field } from '$lib/ui';
  import { stateName, type Moderation } from './states';
  import type { State } from './types';

  /** What editors see on a page of moderated content: where it is, and where it can go. */
  let { id, moderation }: { id: number; moderation: Moderation } = $props();

  let note = $state('');

  function change(state: State) {
    router.post(`/node/${id}/state`, { state, revision: moderation.revision, note });
  }
</script>

{#if moderation.live || moderation.draft || moderation.changes.length}
  <aside
    aria-label="Moderation"
    class="bg-card text-card-foreground mb-8 grid gap-3 rounded-xl border p-4 text-sm shadow-xs"
  >
    <div class="flex flex-wrap items-center gap-x-3 gap-y-2">
      <ClipboardCheck class="text-muted-foreground size-4" aria-hidden="true" />
      <span class="font-medium">Status</span>
      <Badge variant="secondary">{moderation.stateLabel}</Badge>
      {#if moderation.live}
        <span class="text-muted-foreground">This version is not live yet.</span>
        <Link href={moderation.live}>View the live page</Link>
      {:else if moderation.draft}
        <span class="text-muted-foreground">
          A newer version is waiting ({(moderation.draftLabel ?? stateName(moderation.draft)).toLowerCase()}).
        </span>
        <Link href={`/node/${id}/draft`}>View the newer version</Link>
      {/if}
    </div>
    {#if moderation.note}
      <p class="text-muted-foreground m-0">Note: {moderation.note}</p>
    {/if}
    {#if moderation.changes.length}
      <div class="flex flex-wrap items-end gap-3">
        <Field label="Note for the team (optional)" class="min-w-0 flex-1 basis-60">
          {#snippet children(props)}
            <Input {...props} type="text" bind:value={note} />
          {/snippet}
        </Field>
        <div class="flex flex-wrap gap-2">
          {#each moderation.changes as change_ (change_.state)}
            <Button variant={change_.published ? 'default' : 'outline'} onclick={() => change(change_.state)}>
              {change_.label}
            </Button>
          {/each}
        </div>
      </div>
    {/if}
  </aside>
{/if}
