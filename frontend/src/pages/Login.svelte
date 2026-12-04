<script lang="ts">
  import Title from '../lib/Title.svelte';
  import { useForm } from '@inertiajs/svelte';
  import Field from '../lib/Field.svelte';

  const form = useForm({ name: '', password: '' });

  function submit(event: SubmitEvent) {
    event.preventDefault();
    form.post('/user/login', { onError: () => form.reset('password') });
  }
</script>

<Title text="Log in" />

<h1>Log in</h1>
<form onsubmit={submit}>
  <Field label="Name" error={form.errors.name}>
    <input type="text" autocomplete="username" required bind:value={form.name} />
  </Field>
  <Field label="Password">
    <input type="password" autocomplete="current-password" required bind:value={form.password} />
  </Field>
  <button disabled={form.processing}>Log in</button>
</form>
