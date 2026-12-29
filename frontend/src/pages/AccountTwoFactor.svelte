<script lang="ts">
  import Title from '../lib/Title.svelte';
  import { Link, useForm } from '@inertiajs/svelte';
  import Field from '../lib/Field.svelte';

  interface Props {
    available: boolean;
    enrolled: boolean;
    /** The site requires it for one of your roles. */
    required: boolean;
    recoveryLeft: number;
    pending: { secret: string; uri: string } | null;
    /** Only sent once, right after they were made. */
    recoveryCodes: string[] | null;
  }
  let { available, enrolled, required, recoveryLeft, pending, recoveryCodes }: Props = $props();

  const confirm = useForm({ code: '' });
  const disable = useForm({ password: '', code: '' });
  const renew = useForm({ password: '', code: '' });
  const begin = useForm({ password: '' });

  function start(event: SubmitEvent) {
    event.preventDefault();
    begin.post('/user/account/two-factor/start', { onSuccess: () => begin.reset() });
  }
  function confirmCode(event: SubmitEvent) {
    event.preventDefault();
    confirm.post('/user/account/two-factor/confirm', { onSuccess: () => confirm.reset() });
  }
  function turnOff(event: SubmitEvent) {
    event.preventDefault();
    disable.post('/user/account/two-factor/disable', { onSuccess: () => disable.reset() });
  }
  function newCodes(event: SubmitEvent) {
    event.preventDefault();
    renew.post('/user/account/two-factor/recovery', { onSuccess: () => renew.reset() });
  }
</script>

<Title text="Two-factor login" />

<h1>Two-factor login</h1>
<p><Link href="/user/account">Back to your account</Link></p>

{#if recoveryCodes}
  <h2>Your recovery codes</h2>
  <p>
    Save these somewhere safe. Each one works once if you lose your phone. They will not be shown
    again.
  </p>
  <ul class="plain">
    {#each recoveryCodes as code (code)}
      <li><code>{code}</code></li>
    {/each}
  </ul>
{/if}

{#if !available}
  <p class="muted">
    Two-factor login is not available on this site yet. An administrator has to set SECRET_KEY on
    the server.
  </p>
{:else if enrolled}
  <p>Two-factor login is on. You have {recoveryLeft} recovery codes left.</p>

  <h2>Make new recovery codes</h2>
  <p class="muted">The old ones stop working.</p>
  <form onsubmit={newCodes}>
    <Field label="Password" error={renew.errors.password}>
      <input
        type="password"
        autocomplete="current-password"
        required
        bind:value={renew.password}
      />
    </Field>
    <Field label="Code from your app" error={renew.errors.code}>
      <input type="text" autocomplete="one-time-code" required bind:value={renew.code} />
    </Field>
    <button disabled={renew.processing}>Make new codes</button>
  </form>

  {#if required}
    <p class="muted">The site requires two-factor login for your role, so you cannot turn it off.</p>
  {:else}
    <h2>Turn it off</h2>
    <form onsubmit={turnOff}>
      <Field label="Password" error={disable.errors.password}>
        <input
          type="password"
          autocomplete="current-password"
          required
          bind:value={disable.password}
        />
      </Field>
      <Field label="Code from your app" error={disable.errors.code}>
        <input type="text" autocomplete="one-time-code" required bind:value={disable.code} />
      </Field>
      <button class="danger" disabled={disable.processing}>Turn off two-factor login</button>
    </form>
  {/if}
{:else}
  {#if required}
    <p class="moderation" role="status">
      The site requires two-factor login for your role. Set it up to continue.
    </p>
  {/if}
  {#if pending}
    <p>
      In an authenticator app, add an account with this key. If your phone is nearby, you can also
      open the setup link.
    </p>
    <p><code>{pending.secret}</code></p>
    <p><a href={pending.uri}>Open in an authenticator app</a></p>
    <form onsubmit={confirmCode}>
      <Field label="Code from your app" error={confirm.errors.code}>
        <input type="text" autocomplete="one-time-code" required bind:value={confirm.code} />
      </Field>
      <button disabled={confirm.processing}>Turn on two-factor login</button>
    </form>
  {:else}
    <p>Protect your account with a code from an authenticator app.</p>
    <form onsubmit={start}>
      <Field label="Your password" error={begin.errors.password}>
        <input
          type="password"
          autocomplete="current-password"
          required
          bind:value={begin.password}
        />
      </Field>
      <button disabled={begin.processing}>Set up</button>
    </form>
  {/if}
{/if}
