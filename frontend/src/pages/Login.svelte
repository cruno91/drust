<script lang="ts">
  import Title from '../lib/Title.svelte';
  import { Link, useForm } from '@inertiajs/svelte';
  import Field from '../lib/Field.svelte';

  let { canRegister, notice }: { canRegister: boolean; notice: string | null } = $props();

  const form = useForm({ name: '', password: '' });

  function submit(event: SubmitEvent) {
    event.preventDefault();
    form.post('/user/login', { onError: () => form.reset('password') });
  }
</script>

<Title text="Log in" />

<h1>Log in</h1>
{#if notice}<p class="moderation" role="status">{notice}</p>{/if}
<form onsubmit={submit}>
  <Field label="Name or email address" error={form.errors.name}>
    <input type="text" autocomplete="username" required bind:value={form.name} />
  </Field>
  <Field label="Password">
    <input type="password" autocomplete="current-password" required bind:value={form.password} />
  </Field>
  <button disabled={form.processing}>Log in</button>
</form>
<p>
  <Link href="/user/password">Forgot your password?</Link>
  {#if canRegister}
    · <Link href="/user/register">Create an account</Link>
  {/if}
</p>
