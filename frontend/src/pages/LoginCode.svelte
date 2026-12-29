<script lang="ts">
  import Title from '../lib/Title.svelte';
  import { useForm } from '@inertiajs/svelte';
  import Field from '../lib/Field.svelte';

  const form = useForm({ code: '' });

  function submit(event: SubmitEvent) {
    event.preventDefault();
    form.post('/user/login/code', { onError: () => form.reset('code') });
  }
</script>

<Title text="Enter your code" />

<h1>Enter your code</h1>
<p>Open your authenticator app and enter the 6-digit code. You can also use a recovery code.</p>
<form onsubmit={submit}>
  <Field label="Code" error={form.errors.code}>
    <input
      type="text"
      inputmode="text"
      autocomplete="one-time-code"
      required
      bind:value={form.code}
    />
  </Field>
  <button disabled={form.processing}>Log in</button>
</form>
