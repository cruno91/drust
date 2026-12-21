<script lang="ts">
  import Title from '../lib/Title.svelte';
  import { Link, useForm } from '@inertiajs/svelte';
  import Field from '../lib/Field.svelte';

  const form = useForm({ name: '', email: '', password: '' });
  // Set when something is wrong with the whole form, such as too many attempts.
  const problem = $derived((form.errors as Record<string, string>).form);

  function submit(event: SubmitEvent) {
    event.preventDefault();
    form.post('/user/register', { onError: () => form.reset('password') });
  }
</script>

<Title text="Create an account" />

<h1>Create an account</h1>
<form onsubmit={submit}>
  {#if problem}<p class="error" role="alert">{problem}</p>{/if}
  <Field label="Name" error={form.errors.name}>
    <input type="text" autocomplete="username" required bind:value={form.name} />
  </Field>
  <Field label="Email address" error={form.errors.email}>
    <input type="email" autocomplete="email" required bind:value={form.email} />
  </Field>
  <Field label="Password" error={form.errors.password}>
    <input type="password" autocomplete="new-password" required bind:value={form.password} />
  </Field>
  <p class="muted">We will send a link to your email address to confirm it.</p>
  <button disabled={form.processing}>Create account</button>
</form>
<p>Already have an account? <Link href="/user/login">Log in</Link></p>
