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
  });

  function edit(provider: Provider) {
    form.id = provider.id;
    form.label = provider.label;
    form.issuer = provider.issuer;
    form.clientId = provider.clientId;
    form.clientSecret = '';
    form.enabled = provider.enabled;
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
  <div class="scroll">
    <table>
      <thead>
        <tr><th>Name</th><th>Address</th><th>On</th><th>Redirect address to register</th><th></th></tr>
      </thead>
      <tbody>
        {#each providers as provider (provider.id)}
          <tr>
            <th scope="row">{provider.label}</th>
            <td>{provider.issuer}</td>
            <td>{provider.enabled ? 'Yes' : 'No'}</td>
            <td><code>{provider.callback}</code></td>
            <td>
              <button class="secondary" onclick={() => edit(provider)}>Edit</button>
              <button
                class="danger"
                aria-label={`Delete ${provider.label}`}
                onclick={() => remove(provider)}
              >
                Delete
              </button>
            </td>
          </tr>
        {/each}
      </tbody>
    </table>
  </div>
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
  <button disabled={form.processing || !secretKeySet}>Save provider</button>
</form>
