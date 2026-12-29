<script lang="ts">
  import { Link, router, useForm } from '@inertiajs/svelte';
  import { untrack } from 'svelte';
  import { formatDate } from '../lib/date';
  import Field from '../lib/Field.svelte';
  import FieldInput from '../lib/FieldInput.svelte';
  import { emptyValue } from '../lib/fields';
  import Title from '../lib/Title.svelte';
  import type { Errors, FieldValue, FormField, LinkedContent } from '../lib/types';

  interface Token {
    id: number;
    name: string;
    readOnly: boolean;
    expires: number;
    lastUsed: number | null;
  }
  interface Props {
    tokens: Token[];
    days: number[];
    email: string | null;
    providers: { id: string; label: string; linked: boolean }[];
    canClose?: boolean;
    profile: {
      fields: FormField[];
      values: Record<string, FieldValue[]>;
      /** Titles of the content that the profile refers to, if you may view it. */
      content: LinkedContent[];
    };
    errors: Errors;
    emailNotice?: string;
  }
  let {
    tokens,
    days,
    email,
    providers,
    canClose = false,
    profile,
    errors: saved,
    emailNotice,
  }: Props = $props();

  const closing = useForm({ password: '' });

  function close(event: SubmitEvent) {
    event.preventDefault();
    if (confirm('Close your account? This cannot be undone. What you wrote stays on the site.')) {
      closing.post('/user/account/close');
    }
  }

  const emailChange = useForm({ email: '', password: '' });

  function changeEmail(event: SubmitEvent) {
    event.preventDefault();
    emailChange.post('/user/account/email', { onSuccess: () => emailChange.reset() });
  }

  const password = useForm({ current: '', new: '' });

  function changePassword(event: SubmitEvent) {
    event.preventDefault();
    password.post('/user/account/password', { onSuccess: () => password.reset() });
  }

  // The form keeps what the person typed, so it only reads the props once.
  let details = $state(
    untrack(() => ({
      fields: Object.fromEntries(
        profile.fields.map((field) => {
          const values = profile.values[field.name];
          return [field.name, values?.length ? values : field.multiple ? [] : [emptyValue(field)]];
        }),
      ),
    })),
  );
  let savingDetails = $state(false);

  function saveDetails(event: SubmitEvent) {
    event.preventDefault();
    // A copy, because the request cannot contain Svelte's reactive objects.
    router.post('/user/account/profile', $state.snapshot(details), {
      onStart: () => (savingDetails = true),
      onFinish: () => (savingDetails = false),
    });
  }

  let form = $state({ name: '', read_only: true, days: 90 });
  let errors = $state<Errors>({});
  let created = $state('');

  async function create(event: SubmitEvent) {
    event.preventDefault();
    created = '';
    try {
      const response = await fetch('/user/account/tokens', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(form),
      });
      const result = await response.json();
      errors = result.errors ?? {};
      if (!response.ok) return;
      created = result.token;
      form.name = '';
      router.reload();
    } catch {
      errors = { name: 'The token could not be created. Try again.' };
    }
  }

  function remove(token: Token) {
    if (confirm(`Delete “${token.name}”? Programs that use it will stop working.`)) {
      router.post(`/user/account/tokens/${token.id}/delete`);
    }
  }
</script>

<Title text="Your account" />

<h1>Your account</h1>
{#if profile.fields.length}
<h2>Your details</h2>
<form onsubmit={saveDetails}>
  {#each profile.fields as field (field.name)}
    <FieldInput
      {field}
      media={[]}
      content={profile.content}
      bind:values={details.fields[field.name]}
      error={saved[`fields.${field.name}`]}
    />
  {/each}
  <button disabled={savingDetails}>Save details</button>
</form>
{/if}

<h2>Email address</h2>
<p>Your address is {email ?? 'not set'}.</p>
{#if emailNotice}<p class="moderation" role="status">{emailNotice}</p>{/if}
<form onsubmit={changeEmail}>
  <Field label="New email address" error={emailChange.errors.email}>
    <input type="email" autocomplete="email" required bind:value={emailChange.email} />
  </Field>
  <Field label="Your password" error={emailChange.errors.password}>
    <input
      type="password"
      autocomplete="current-password"
      required
      bind:value={emailChange.password}
    />
  </Field>
  <button disabled={emailChange.processing}>Change email address</button>
</form>

{#if providers.length}
  <h2>Other ways to log in</h2>
  <ul class="plain">
    {#each providers as provider (provider.id)}
      <li class="row">
        <span>{provider.label}</span>
        {#if provider.linked}
          <button
            class="secondary"
            aria-label={`Unlink ${provider.label}`}
            onclick={() => router.post(`/user/account/sso/${provider.id}/unlink`)}
          >
            Unlink
          </button>
        {:else}
          <a href={`/user/account/sso/${provider.id}`}>Link this account</a>
        {/if}
      </li>
    {/each}
  </ul>
{/if}

<h2>Two-factor login</h2>
<p><Link href="/user/account/two-factor">Set up or change two-factor login</Link></p>

<h2>Change your password</h2>
<form onsubmit={changePassword}>
  <Field label="Current password" error={password.errors.current}>
    <input
      type="password"
      autocomplete="current-password"
      required
      bind:value={password.current}
    />
  </Field>
  <Field label="New password" error={password.errors.new}>
    <input type="password" autocomplete="new-password" required bind:value={password.new} />
  </Field>
  <p class="muted">Changing your password logs you out everywhere else.</p>
  <button disabled={password.processing}>Change password</button>
</form>

<h2>Access tokens</h2>
<p class="muted">
  Programs can use a token to do what you can do, through the site's
  <a href="/api/v1/openapi.json">API</a>. Keep tokens as safe as your password.
</p>
{#if created}
  <div class="moderation" role="status">
    <p>Copy your new token now. It will not be shown again.</p>
    <input type="text" readonly aria-label="New token" value={created} />
  </div>
{/if}
{#if tokens.length}
  <div class="scroll">
    <table>
      <thead>
        <tr><th>Name</th><th>Can</th><th>Last used</th><th>Expires</th><th></th></tr>
      </thead>
      <tbody>
        {#each tokens as token (token.id)}
          <tr>
            <td>{token.name}</td>
            <td>{token.readOnly ? 'Read' : 'Read and change'}</td>
            <td>{token.lastUsed ? formatDate(token.lastUsed) : 'Never'}</td>
            <td>{formatDate(token.expires)}</td>
            <td><button class="plain" onclick={() => remove(token)}>Delete</button></td>
          </tr>
        {/each}
      </tbody>
    </table>
  </div>
{/if}

<h2>Create a token</h2>
<form onsubmit={create}>
  <Field label="What it is for" error={errors.name}>
    <input type="text" placeholder="Mobile app" bind:value={form.name} />
  </Field>
  <Field label="Works for">
    <select bind:value={form.days}>
      {#each days as number (number)}<option value={number}>{number} days</option>{/each}
    </select>
  </Field>
  <label class="check"><input type="checkbox" bind:checked={form.read_only} /> Can only read</label>
  <button>Create token</button>
</form>

{#if canClose}
  <h2>Close your account</h2>
  <p class="muted">
    This deletes your account, your tokens and your profile. What you wrote stays on the site,
    without your name.
  </p>
  <form onsubmit={close}>
    <Field label="Your password" error={closing.errors.password}>
      <input type="password" autocomplete="current-password" bind:value={closing.password} />
    </Field>
    <button class="danger" disabled={closing.processing}>Close my account</button>
  </form>
{/if}
