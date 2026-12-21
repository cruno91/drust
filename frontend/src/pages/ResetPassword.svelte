<script lang="ts">
  import Title from '../lib/Title.svelte';
  import { useForm } from '@inertiajs/svelte';
  import Field from '../lib/Field.svelte';

  let { name, signingUp }: { name: string; signingUp: boolean } = $props();

  const form = useForm({ password: '' });

  function submit(event: SubmitEvent) {
    event.preventDefault();
    // The link is part of this page's address.
    form.post(window.location.pathname, { onError: () => form.reset('password') });
  }
</script>

<Title text={signingUp ? 'Choose your password' : 'Choose a new password'} />

{#if signingUp}
  <h1>Choose your password</h1>
  <p>This is for the account {name}.</p>
{:else}
  <h1>Choose a new password</h1>
  <p class="muted">
    This logs you out everywhere and deletes your access tokens. You can make new tokens afterwards.
  </p>
{/if}
<form onsubmit={submit}>
  <Field label="New password" error={form.errors.password}>
    <input type="password" autocomplete="new-password" required bind:value={form.password} />
  </Field>
  <button disabled={form.processing}>{signingUp ? 'Save password' : 'Change password'}</button>
</form>
