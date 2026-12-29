<script lang="ts">
  import Title from '../lib/Title.svelte';
  import { Link, router } from '@inertiajs/svelte';
  import Field from '../lib/Field.svelte';
  import type { Errors } from '../lib/types';

  interface Redirect {
    source: string;
    target: string;
    toContent: boolean;
    status: number;
    automatic: boolean;
  }
  let {
    redirects,
    page,
    pages,
    errors,
  }: { redirects: Redirect[]; page: number; pages: number; errors: Errors } = $props();

  let form = $state({ source: '', target: '', status: 301 });

  function add(event: SubmitEvent) {
    event.preventDefault();
    router.post('/admin/config/redirects', $state.snapshot(form), {
      onSuccess: () => (form = { source: '', target: '', status: 301 }),
    });
  }

  function remove(redirect: Redirect) {
    if (confirm(`Delete the redirect from ${redirect.source}?`)) {
      router.post('/admin/config/redirects/delete', { source: redirect.source });
    }
  }
</script>

<Title text="Redirects" />

<h1>Redirects</h1>
<p class="muted">
  Visitors who open an old path are sent to the new one. When you change the path of content, a
  redirect from the old path is added for you.
</p>

{#if redirects.length}
  <table>
    <thead>
      <tr><th>From</th><th>To</th><th>Type</th><th></th></tr>
    </thead>
    <tbody>
      {#each redirects as redirect (redirect.source)}
        <tr>
          <td><code>{redirect.source}</code></td>
          <td>
            <code>{redirect.target}</code>
            {#if redirect.automatic}<span class="muted">(added automatically)</span>{/if}
          </td>
          <td>{redirect.status}</td>
          <td><button type="button" class="plain" onclick={() => remove(redirect)}>Delete</button></td>
        </tr>
      {/each}
    </tbody>
  </table>
  {#if pages > 1}
    <p class="row">
      {#if page > 1}<Link href={`/admin/config/redirects?page=${page - 1}`}>Newer</Link>{/if}
      <span class="muted">Page {page} of {pages}</span>
      {#if page < pages}<Link href={`/admin/config/redirects?page=${page + 1}`}>Older</Link>{/if}
    </p>
  {/if}
{:else}
  <p class="muted">There are no redirects yet.</p>
{/if}

<h2>Add a redirect</h2>
<form onsubmit={add}>
  <Field label="Old path" error={errors.source}>
    <input type="text" placeholder="/old-page" bind:value={form.source} />
  </Field>
  <Field label="New path or address" error={errors.target}>
    <input type="text" placeholder="/new-page or https://example.com/page" bind:value={form.target} />
  </Field>
  <Field label="How it works" error={errors.status}>
    <select bind:value={form.status}>
      <option value={301}>Moved for good (301)</option>
      <option value={302}>Moved for now (302)</option>
      <option value={307}>Temporary, keeps the method (307)</option>
      <option value={308}>Permanent, keeps the method (308)</option>
    </select>
  </Field>
  <button>Add redirect</button>
</form>
