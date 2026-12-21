<script lang="ts">
  import Title from '../lib/Title.svelte';
  import { useForm } from '@inertiajs/svelte';
  import Field from '../lib/Field.svelte';

  const form = useForm({ password: '' });

  function submit(event: SubmitEvent) {
    event.preventDefault();
    // The link is part of this page's address.
    form.post(window.location.pathname, { onError: () => form.reset('password') });
  }
</script>

<Title text="Choose a new password" />

<h1>Choose a new password</h1>
<form onsubmit={submit}>
  <Field label="New password" error={form.errors.password}>
    <input type="password" autocomplete="new-password" required bind:value={form.password} />
  </Field>
  <button disabled={form.processing}>Change password</button>
</form>
