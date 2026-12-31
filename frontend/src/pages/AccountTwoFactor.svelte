<script lang="ts">
  import { page, useForm } from '@inertiajs/svelte';
  import Check from '@lucide/svelte/icons/check';
  import Copy from '@lucide/svelte/icons/copy';
  import Download from '@lucide/svelte/icons/download';
  import ExternalLink from '@lucide/svelte/icons/external-link';
  import { Badge } from '$lib/components/ui/badge';
  import { Button } from '$lib/components/ui/button';
  import * as Card from '$lib/components/ui/card';
  import { Input } from '$lib/components/ui/input';
  import PasswordField from '$lib/PasswordField.svelte';
  import { Field, FormActions, Notice, PageHeader } from '$lib/ui';
  import { encode } from 'uqr';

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

  /** The key in groups of four, which is easier to type into an app. */
  const grouped = $derived(pending?.secret.match(/.{1,4}/g)?.join(' ') ?? '');

  /**
   * The setup link as a QR code: one square per dark module, with the quiet
   * zone of four modules that scanners need around it.
   */
  const qr = $derived.by(() => {
    if (!pending) return null;
    const { size, data } = encode(pending.uri, { ecc: 'M', border: 4 });
    const path = data
      .flatMap((row, y) => row.map((dark, x) => (dark ? `M${x} ${y}h1v1h-1z` : '')))
      .join('');
    return { size, path };
  });

  // What was copied last, said politely to screen readers too.
  let copied = $state<'secret' | 'codes' | null>(null);
  async function copy(text: string, what: 'secret' | 'codes') {
    try {
      await navigator.clipboard.writeText(text);
      copied = what;
    } catch {
      // Without the clipboard the text can still be selected and copied by hand.
      copied = null;
    }
  }

  function download(codes: string[]) {
    const text = [`Recovery codes for ${page.props.site.name}`, 'Each one works once.', '', ...codes, ''].join('\n');
    const link = document.createElement('a');
    link.href = URL.createObjectURL(new Blob([text], { type: 'text/plain' }));
    link.download = 'recovery-codes.txt';
    link.click();
    URL.revokeObjectURL(link.href);
  }
</script>

{#snippet codeField(form: { code: string; errors: Partial<Record<string, string>> })}
  <Field
    label="Code from your app"
    description="The 6-digit code that your authenticator app shows now."
    error={form.errors.code}
    required
  >
    {#snippet children(props)}
      <Input
        {...props}
        type="text"
        name="code"
        inputmode="numeric"
        autocomplete="one-time-code"
        class="font-mono tracking-[0.2em]"
        bind:value={form.code}
      />
    {/snippet}
  </Field>
{/snippet}

<PageHeader
  title="Two-factor login"
  description="Logging in takes your password and a code from an app on your phone, so a stolen password is not enough."
  breadcrumbs={[{ label: 'Your account', href: '/user/account' }]}
>
  {#snippet actions()}
    {#if available}
      {#if enrolled}<Badge class="bg-success text-success-foreground">On</Badge>{:else}<Badge variant="outline"
          >Off</Badge
        >{/if}
    {/if}
  {/snippet}
</PageHeader>

<p class="sr-only" aria-live="polite">
  {copied === 'secret' ? 'The key is copied.' : copied === 'codes' ? 'The recovery codes are copied.' : ''}
</p>

<div class="grid max-w-3xl gap-6">
  {#if recoveryCodes}
    <Card.Root class="ring-warning/60">
      <Card.Header>
        <Card.Title><h2 class="m-0 text-base font-semibold">Your recovery codes</h2></Card.Title>
        <Card.Description>
          If you lose your phone, each of these lets you log in once instead of a code from the app.
        </Card.Description>
      </Card.Header>
      <Card.Content class="gap-4">
        <Notice variant="warning" class="my-0" title="This is the only time they are shown.">
          <p>Save them now, in a password manager or on paper, somewhere other than your phone.</p>
        </Notice>
        <ul class="m-0 grid list-none grid-cols-1 gap-2 p-0 font-mono text-sm min-[400px]:grid-cols-2">
          {#each recoveryCodes as code (code)}
            <li class="bg-muted rounded-md px-3 py-2 break-all">{code}</li>
          {/each}
        </ul>
        <div class="flex flex-wrap gap-2">
          <Button variant="outline" onclick={() => copy(recoveryCodes!.join('\n'), 'codes')}>
            {#if copied === 'codes'}<Check aria-hidden="true" />Copied{:else}<Copy aria-hidden="true" />Copy the codes{/if}
          </Button>
          <Button variant="outline" onclick={() => download(recoveryCodes!)}>
            <Download aria-hidden="true" />Download as a text file
          </Button>
        </div>
      </Card.Content>
    </Card.Root>
  {/if}

  {#if !available}
    <Notice variant="warning" class="my-0" title="Two-factor login is not available on this site yet.">
      <p>An administrator has to set SECRET_KEY on the server.</p>
    </Notice>
  {:else if enrolled}
    <Card.Root>
      <Card.Header>
        <Card.Title><h2 class="m-0 text-base font-semibold">Make new recovery codes</h2></Card.Title>
        <Card.Description>
          You have {recoveryLeft}
          {recoveryLeft === 1 ? 'recovery code' : 'recovery codes'} left. New ones replace them, and the old
          ones stop working.
        </Card.Description>
      </Card.Header>
      <Card.Content>
        <form class="grid max-w-none gap-5" onsubmit={newCodes}>
          <div class="grid items-start gap-5 sm:grid-cols-2">
            <PasswordField
              label="Password"
              name="password"
              autocomplete="current-password"
              required
              error={renew.errors.password}
              bind:value={renew.password}
            />
            {@render codeField(renew)}
          </div>
          <FormActions>
            <Button type="submit" disabled={renew.processing}>Make new codes</Button>
          </FormActions>
        </form>
      </Card.Content>
    </Card.Root>

    <Card.Root>
      <Card.Header>
        <Card.Title><h2 class="m-0 text-base font-semibold">Turn it off</h2></Card.Title>
        <Card.Description>
          {required
            ? 'The site requires two-factor login for your role, so you cannot turn it off.'
            : 'Logging in then takes only your password, and the recovery codes stop working.'}
        </Card.Description>
      </Card.Header>
      {#if !required}
        <Card.Content>
          <form class="grid max-w-none gap-5" onsubmit={turnOff}>
            <div class="grid items-start gap-5 sm:grid-cols-2">
              <PasswordField
                label="Password"
                name="password"
                autocomplete="current-password"
                required
                error={disable.errors.password}
                bind:value={disable.password}
              />
              {@render codeField(disable)}
            </div>
            <FormActions>
              <Button type="submit" variant="destructive" disabled={disable.processing}>Turn off two-factor login</Button>
            </FormActions>
          </form>
        </Card.Content>
      {/if}
    </Card.Root>
  {:else}
    {#if required}
      <Notice variant="warning" class="my-0">The site requires two-factor login for your role. Set it up to continue.</Notice>
    {/if}
    {#if pending}
      <Card.Root>
        <Card.Header>
          <Card.Title><h2 class="m-0 text-base font-semibold">Add this site to your app</h2></Card.Title>
          <Card.Description>
            Use an authenticator app on your phone, or a password manager that makes codes. Scan the
            QR code with it, or type in the setup key.
          </Card.Description>
        </Card.Header>
        <Card.Content class="gap-6">
          {#if qr}
            <div class="grid justify-items-start gap-2">
              <p class="m-0 text-sm">Scan this with the app:</p>
              <!-- Always dark on white, whatever the theme: that is what scanners read.
                   The key and the link below say the same in text. -->
              <svg
                role="img"
                aria-label="QR code for adding this site to your authenticator app"
                viewBox="0 0 {qr.size} {qr.size}"
                shape-rendering="crispEdges"
                class="aspect-square w-48 max-w-full rounded-md border"
              >
                <rect width={qr.size} height={qr.size} fill="#ffffff" />
                <path d={qr.path} fill="#000000" />
              </svg>
            </div>
          {/if}
          <div class="grid gap-2">
            <h3 class="m-0 text-sm font-medium">Setup key</h3>
            <div class="flex flex-wrap items-center gap-2">
              <code
                class="bg-muted rounded-md px-3 py-2 font-mono text-base tracking-wider break-all">{grouped}</code
              >
              <Button variant="outline" size="sm" onclick={() => copy(pending!.secret, 'secret')}>
                {#if copied === 'secret'}<Check aria-hidden="true" />Copied{:else}<Copy aria-hidden="true" />Copy the key{/if}
              </Button>
            </div>
            <p class="text-muted-foreground m-0 text-sm">
              Type it without the spaces if your app asks. It is a time-based key.
            </p>
          </div>
          <p class="m-0 text-sm">
            On this phone? <a href={pending.uri}
              >Open in your authenticator app<ExternalLink class="ml-1 inline size-3.5 align-[-2px]" aria-hidden="true" /></a
            >
          </p>
          <form class="grid max-w-none gap-5 border-t pt-5" onsubmit={confirmCode}>
            <p class="m-0 text-sm">Then enter the code that the app shows, to check that it works.</p>
            <div class="sm:max-w-xs">{@render codeField(confirm)}</div>
            <FormActions class="border-t-0 pt-0">
              <Button type="submit" disabled={confirm.processing}>Turn on two-factor login</Button>
            </FormActions>
          </form>
        </Card.Content>
      </Card.Root>
    {:else}
      <Card.Root>
        <Card.Header>
          <Card.Title><h2 class="m-0 text-base font-semibold">Set it up</h2></Card.Title>
          <Card.Description>
            You need an authenticator app on your phone. First enter your password, to show that it is
            you.
          </Card.Description>
        </Card.Header>
        <Card.Content>
          <form class="grid max-w-none gap-5" onsubmit={start}>
            <PasswordField
              label="Your password"
              name="password"
              autocomplete="current-password"
              required
              error={begin.errors.password}
              bind:value={begin.password}
              class="sm:max-w-sm"
            />
            <FormActions>
              <Button type="submit" disabled={begin.processing}>Set up</Button>
            </FormActions>
          </form>
        </Card.Content>
      </Card.Root>
    {/if}
  {/if}
</div>
