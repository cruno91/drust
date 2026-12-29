<script lang="ts">
  import Title from '../lib/Title.svelte';
  import { Link, router, useForm } from '@inertiajs/svelte';
  import Field from '../lib/Field.svelte';
  import type { Errors } from '../lib/types';

  interface Provider {
    id: string;
    label: string;
    issuer: string;
    clientId: string;
    hasSecret: boolean;
    enabled: boolean;
    linkByEmail: boolean;
    callback: string;
  }
  interface Props {
    providers: Provider[];
    secretKeySet: boolean;
    callbackBase: string;
    errors: Errors;
  }
  let { providers, secretKeySet, callbackBase, errors }: Props = $props();

  const form = useForm({
    id: '',
    label: '',
    issuer: '',
    clientId: '',
    clientSecret: '',
    enabled: true,
    linkByEmail: false,
  });

  function edit(provider: Provider) {
    form.id = provider.id;
    form.label = provider.label;
    form.issuer = provider.issuer;
    form.clientId = provider.clientId;
    form.clientSecret = '';
    form.enabled = provider.enabled;
    form.linkByEmail = provider.linkByEmail;
  }

  function save(event: SubmitEvent) {
    event.preventDefault();
    form.post('/admin/people/sso', { onSuccess: () => form.reset() });
  }

  function remove(provider: Provider) {
    if (confirm(`Delete ${provider.label}? Everyone's link to it is removed.`)) {
      router.post(`/admin/people/sso/${provider.id}/delete`);
    }
  }
</script>

<style>
  .wrap {
    overflow-wrap: anywhere;
  }
</style>

<Title text="Single sign-on" />

<h1>Single sign-on</h1>
<p><Link href="/admin/people">Back to people</Link></p>
<p class="muted">
  People can log in with an account from an OpenID Connect provider, such as Google, Microsoft,
  Okta or Keycloak. Their own account is linked by a confirmed email address, or by linking it
  from their account page. The provider's own second step applies, so they are not asked for a
  code here.
</p>
{#if !secretKeySet}
  <p class="error" role="alert">
    Set SECRET_KEY on the server before adding a provider. It protects the client secrets.
  </p>
{/if}

{#if providers.length}
  {#each providers as provider (provider.id)}
    <section class="card" aria-label={provider.label}>
      <h2>{provider.label}</h2>
      <p class="muted">
        {provider.issuer} · {provider.enabled ? 'Offered on the login page' : 'Turned off'}
      </p>
      <p>Redirect address to register at the provider:</p>
      <p><code class="wrap">{provider.callback}</code></p>
      <div class="row">
        <button class="secondary" onclick={() => edit(provider)}>Edit</button>
        <button
          class="danger"
          aria-label={`Delete ${provider.label}`}
          onclick={() => remove(provider)}
        >
          Delete
        </button>
      </div>
    </section>
  {/each}
{:else}
  <p>No providers yet.</p>
{/if}

<h2>Add or change a provider</h2>
<p class="muted">
  Register this site at the provider first. Its redirect address is <code>{callbackBase}</code>
  followed by the ID below and <code>/callback</code>.
</p>
<form onsubmit={save}>
  {#if errors.form}<p class="error" role="alert">{errors.form}</p>{/if}
  <Field label="ID (letters, digits, - and _)">
    <input type="text" required bind:value={form.id} />
  </Field>
  <Field label="Name on the button">
    <input type="text" required bind:value={form.label} />
  </Field>
  <Field label="Address of the provider">
    <input type="url" required placeholder="https://accounts.example.com" bind:value={form.issuer} />
  </Field>
  <p class="muted">
    Changing this address unlinks everyone who signed in through this provider. They can link
    again from their account.
  </p>
  <Field label="Client ID">
    <input type="text" required autocomplete="off" bind:value={form.clientId} />
  </Field>
  <Field label="Client secret (leave empty to keep the saved one)">
    <input type="password" autocomplete="off" bind:value={form.clientSecret} />
  </Field>
  <label class="check">
    <input type="checkbox" bind:checked={form.enabled} />
    Offer this on the login page
  </label>
  <label class="check">
    <input type="checkbox" bind:checked={form.linkByEmail} />
    Link existing accounts by verified email
  </label>
  <p class="muted">
    Anyone the provider says owns an email address can sign in to the local account with that
    address, so only turn this on for providers that verify email properly.
  </p>
  <button disabled={form.processing || !secretKeySet}>Save provider</button>
</form>
