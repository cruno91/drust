<script lang="ts">
  import Title from '../lib/Title.svelte';
  import { Link, useForm } from '@inertiajs/svelte';
  import Field from '../lib/Field.svelte';

  let { sent, message }: { sent: boolean; message?: string } = $props();

  const form = useForm({ email: '' });

  function submit(event: SubmitEvent) {
    event.preventDefault();
    form.post('/user/password');
  }
</script>

<Title text="Forgot your password?" />

<h1>Forgot your password?</h1>
{#if sent}
  <p role="status">{message}</p>
  <p><Link href="/user/login">Back to log in</Link></p>
{:else}
  <p>Enter the email address of your account. We will send you a link to choose a new password.</p>
  <form onsubmit={submit}>
    <Field label="Email address" error={form.errors.email}>
      <input type="email" autocomplete="email" required bind:value={form.email} />
    </Field>
    <button disabled={form.processing}>Send link</button>
  </form>
{/if}
