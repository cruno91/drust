<script lang="ts">
  import Title from '../lib/Title.svelte';
  import { Link, useForm } from '@inertiajs/svelte';
  import Field from '../lib/Field.svelte';

  interface Props {
    canRegister: boolean;
    notice: string | null;
    providers: { id: string; label: string }[];
  }
  let { canRegister, notice, providers }: Props = $props();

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
{#if providers.length}
  <h2>Or log in with</h2>
  <ul class="plain">
    {#each providers as provider (provider.id)}
      <!-- A plain link: the provider's page is another website. -->
      <li><a href={`/user/sso/${provider.id}`}>{provider.label}</a></li>
    {/each}
  </ul>
{/if}
<p>
  <Link href="/user/password">Forgot your password?</Link>
  {#if canRegister}
    · <Link href="/user/register">Create an account</Link>
  {/if}
</p>
