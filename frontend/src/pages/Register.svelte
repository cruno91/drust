<script lang="ts">
  import Title from '../lib/Title.svelte';
  import { Link, useForm } from '@inertiajs/svelte';
  import Field from '../lib/Field.svelte';

  const form = useForm({ name: '', email: '' });
  // Set when something is wrong with the whole form, such as too many attempts.
  const problem = $derived((form.errors as Record<string, string>).form);

  function submit(event: SubmitEvent) {
    event.preventDefault();
    form.post('/user/register');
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
  <p class="muted">We will send a link to your email address. You choose your password after you open it.</p>
  <button disabled={form.processing}>Create account</button>
</form>
<p>Already have an account? <Link href="/user/login">Log in</Link></p>
