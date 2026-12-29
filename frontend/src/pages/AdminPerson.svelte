<script lang="ts">
  import { Link, router } from '@inertiajs/svelte';
  import Title from '../lib/Title.svelte';
  import type { Errors } from '../lib/types';

  interface Props {
    id: number;
    name: string;
    email: string | null;
    isSelf: boolean;
    /** How many pieces of content the person owns. */
    owned: number;
    /** Their profile fields, or nothing if you may not see them. */
    profile: { fields: { name: string; label: string; values: string[] }[] } | null;
    errors: Errors;
  }
  let { id, name, email, isSelf, owned, profile, errors }: Props = $props();

  // There is no default: the choice is made every time.
  let content = $state<'keep' | 'delete' | ''>('');

  function remove(event: SubmitEvent) {
    event.preventDefault();
    if (!content) return;
    const what = content === 'delete' ? ' and the content they own' : '';
    if (confirm(`Delete the account of ${name}${what}? This cannot be undone.`)) {
      router.post(`/admin/people/${id}/delete`, { content });
    }
  }
</script>

<Title text={name} />

<h1>{name}</h1>
<p><Link href="/admin/people">Back to people</Link></p>
<p>{email ?? 'No email address'}</p>

{#if profile}
  <h2>Profile</h2>
  {#if profile.fields.length}
    <dl>
      {#each profile.fields as field (field.name)}
        <dt>{field.label}</dt>
        <dd>
          {#if field.values.length}
            {#each field.values as value}<div>{value}</div>{/each}
          {:else}
            <span class="muted">Not filled in</span>
          {/if}
        </dd>
      {/each}
    </dl>
  {:else}
    <p class="muted">The site has no profile fields.</p>
  {/if}
{/if}

<h2>Delete the account</h2>
{#if isSelf}
  <p class="muted">You cannot delete your own account here.</p>
{:else}
  <form onsubmit={remove}>
    {#if errors.delete}<p class="error" role="alert">{errors.delete}</p>{/if}
    <p>
      Their sessions, tokens and waiting emails are deleted with the account.
      {owned === 1 ? 'They own 1 piece of content.' : `They own ${owned} pieces of content.`}
      Media they uploaded always stays.
    </p>
    <fieldset class="field">
      <legend>What happens to their content</legend>
      <label class="check">
        <input type="radio" name="content" value="keep" bind:group={content} />
        Keep it, without an owner
      </label>
      <label class="check">
        <input type="radio" name="content" value="delete" bind:group={content} />
        Delete it with the account
      </label>
    </fieldset>
    <button class="danger" disabled={!content}>Delete account</button>
  </form>
{/if}
