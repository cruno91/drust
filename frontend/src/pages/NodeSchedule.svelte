<script lang="ts">
  import Title from '../lib/Title.svelte';
  import Field from '../lib/Field.svelte';
  import { Link, router } from '@inertiajs/svelte';
  import type { Errors, NodeSummary } from '../lib/types';

  interface Schedule {
    id: number;
    label: string;
    runAt: number;
    by: string | null;
    state: 'waiting' | 'done' | 'failed';
    outcome: string | null;
    waiting: boolean;
  }
  interface PreviewLink {
    id: number;
    by: string | null;
    created: number;
    expires: number;
    headless: boolean;
  }
  interface Props {
    node: NodeSummary;
    revision: number | null;
    revisionTitle: string;
    changes: { id: string; label: string }[];
    schedules: Schedule[];
    links: PreviewLink[];
    newLink: string | null;
    canOpenPreview: boolean;
    errors: Errors;
  }
  let { node, revision, revisionTitle, changes, schedules, links, newLink, canOpenPreview, errors }: Props =
    $props();

  let transition = $state('');
  let at = $state('');
  let days = $state(7);
  const zone = Intl.DateTimeFormat().resolvedOptions().timeZone;
  const time = (seconds: number) => new Date(seconds * 1000).toLocaleString();
  const states = { waiting: 'Waiting', done: 'Done', failed: 'Did not happen' };

  function schedule(event: SubmitEvent) {
    event.preventDefault();
    const runAt = Math.floor(new Date(at).getTime() / 1000);
    router.post(`/node/${node.id}/schedule`, {
      revision,
      transition: transition || changes[0]?.id,
      runAt: Number.isNaN(runAt) ? 0 : runAt,
    });
  }

  function share(event: SubmitEvent) {
    event.preventDefault();
    router.post(`/node/${node.id}/preview-links`, { days });
  }
</script>

<Title text={`Schedule and share ${node.title}`} />

<p><Link href={node.url}>{node.title}</Link></p>
<h1>Schedule and share</h1>

<section class="card">
  <h2>Schedule a change</h2>
  {#if changes.length}
    <p class="muted">
      This changes the newest version, “{revisionTitle}”. It happens within a minute of the time
      you choose.
    </p>
    <form onsubmit={schedule}>
      <Field label="Change" error={errors.transition}>
        <select bind:value={transition}>
          {#each changes as change (change.id)}
            <option value={change.id}>{change.label}</option>
          {/each}
        </select>
      </Field>
      <Field label={`When (time zone: ${zone})`} error={errors.runAt}>
        <input type="datetime-local" bind:value={at} required />
      </Field>
      {#if errors.revision}<p class="error" role="alert">{errors.revision}</p>{/if}
      {#if errors.by}<p class="error" role="alert">{errors.by}</p>{/if}
      <button>Schedule</button>
    </form>
  {:else}
    <p>You cannot make a change to this version later.</p>
  {/if}
  {#if schedules.length}
    <h3>Scheduled changes</h3>
    <div class="scroll">
      <table>
        <thead><tr><th>Change</th><th>When</th><th>Set by</th><th>Status</th><th></th></tr></thead>
        <tbody>
          {#each schedules as item (item.id)}
            <tr>
              <td>{item.label}</td>
              <td>{time(item.runAt)}</td>
              <td>{item.by ?? 'Someone who is gone'}</td>
              <td>
                {states[item.state]}{#if item.outcome}: {item.outcome}{/if}
              </td>
              <td>
                {#if item.waiting}
                  <button
                    class="secondary"
                    onclick={() => router.post(`/node/${node.id}/schedule/${item.id}/cancel`)}
                  >
                    Cancel
                  </button>
                {/if}
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
  {/if}
</section>

{#if canOpenPreview}
  <section class="card">
    <h2>Open the preview</h2>
    <p class="muted">
      Shows the newest version on your website. The link works for one hour.
    </p>
    <form method="post" action={`/node/${node.id}/open-preview`} target="_blank" rel="noopener noreferrer">
      <button>Open preview</button>
    </form>
  </section>
{/if}

<section class="card">
  <h2>Share a preview</h2>
  <p class="muted">
    Anyone with the link can see the newest version, even if it is not published. Search engines
    are told to leave it out.
  </p>
  {#if newLink}
    <div role="status">
      <p>Copy this link now. It will not be shown again.</p>
      <p><code>{newLink}</code></p>
    </div>
  {/if}
  <form onsubmit={share}>
    <Field label="Works for (days, 1 to 30)" error={errors.days}>
      <input type="number" min="1" max="30" bind:value={days} />
    </Field>
    <button>Make a link</button>
  </form>
  {#if links.length}
    <h3>Links that work</h3>
    <div class="scroll">
      <table>
        <thead><tr><th>Made</th><th>By</th><th>Works until</th><th></th></tr></thead>
        <tbody>
          {#each links as link (link.id)}
            <tr>
              <td>{time(link.created)}</td>
              <td>{link.by ?? 'Someone who is gone'}</td>
              <td>{time(link.expires)}</td>
              <td>
                <button
                  class="danger"
                  onclick={() => router.post(`/node/${node.id}/preview-links/${link.id}/revoke`)}
                >
                  Stop this link
                </button>
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
  {/if}
</section>
