<script lang="ts">
  import { Link, router, useForm } from '@inertiajs/svelte';
  import Check from '@lucide/svelte/icons/check';
  import Copy from '@lucide/svelte/icons/copy';
  import KeyRound from '@lucide/svelte/icons/key-round';
  import ShieldCheck from '@lucide/svelte/icons/shield-check';
  import { untrack } from 'svelte';
  import { Badge } from '$lib/components/ui/badge';
  import { Button, buttonVariants } from '$lib/components/ui/button';
  import * as Card from '$lib/components/ui/card';
  import { Checkbox } from '$lib/components/ui/checkbox';
  import { Input } from '$lib/components/ui/input';
  import { NativeSelect, NativeSelectOption } from '$lib/components/ui/native-select';
  import PasswordField from '$lib/PasswordField.svelte';
  import { ConfirmDialog, EmptyState, Field, FormActions, Notice, PageHeader, TableCard } from '$lib/ui';
  import { formatDate } from '../lib/date';
  import FieldInput from '../lib/FieldInput.svelte';
  import { emptyValue } from '../lib/fields';
  import type { Errors, FieldValue, FormField, LinkedContent } from '../lib/types';

  interface Token {
    id: number;
    name: string;
    readOnly: boolean;
    expires: number;
    lastUsed: number | null;
  }
  interface Props {
    tokens: Token[];
    days: number[];
    email: string | null;
    providers: { id: string; label: string; linked: boolean }[];
    canClose?: boolean;
    profile: {
      fields: FormField[];
      values: Record<string, FieldValue[]>;
      /** Titles of the content that the profile refers to, if you may view it. */
      content: LinkedContent[];
    };
    errors: Errors;
    emailNotice?: string;
  }
  let {
    tokens,
    days,
    email,
    providers,
    canClose = false,
    profile,
    errors: saved,
    emailNotice,
  }: Props = $props();

  const closing = useForm({ password: '' });

  function close() {
    closing.post('/user/account/close');
  }

  const emailChange = useForm({ email: '', password: '' });

  function changeEmail(event: SubmitEvent) {
    event.preventDefault();
    emailChange.post('/user/account/email', { onSuccess: () => emailChange.reset() });
  }

  const password = useForm({ current: '', new: '' });

  function changePassword(event: SubmitEvent) {
    event.preventDefault();
    password.post('/user/account/password', { onSuccess: () => password.reset() });
  }

  // The form keeps what the person typed, so it only reads the props once.
  let details = $state(
    untrack(() => ({
      fields: Object.fromEntries(
        profile.fields.map((field) => {
          const values = profile.values[field.name];
          return [field.name, values?.length ? values : field.multiple ? [] : [emptyValue(field)]];
        }),
      ),
    })),
  );
  let savingDetails = $state(false);

  function saveDetails(event: SubmitEvent) {
    event.preventDefault();
    // A copy, because the request cannot contain Svelte's reactive objects.
    router.post('/user/account/profile', $state.snapshot(details), {
      onStart: () => (savingDetails = true),
      onFinish: () => (savingDetails = false),
    });
  }

  let form = $state({ name: '', read_only: true, days: 90 });
  let errors = $state<Errors>({});
  let created = $state('');
  let creating = $state(false);

  async function create(event: SubmitEvent) {
    event.preventDefault();
    created = '';
    copied = false;
    creating = true;
    try {
      const response = await fetch('/user/account/tokens', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(form),
      });
      const result = await response.json();
      errors = result.errors ?? {};
      if (!response.ok) {
        // As after any form that comes back with errors, the field to fix gets the focus.
        queueMicrotask(() => document.querySelector<HTMLElement>('#token-form [aria-invalid="true"]')?.focus());
        return;
      }
      created = result.token;
      form.name = '';
      router.reload();
    } catch {
      errors = { name: 'The token could not be created. Try again.' };
    } finally {
      creating = false;
    }
  }

  function remove(token: Token) {
    router.post(`/user/account/tokens/${token.id}/delete`);
  }

  let copied = $state(false);
  async function copyToken() {
    try {
      await navigator.clipboard.writeText(created);
      copied = true;
    } catch {
      // Without the clipboard, the token can still be selected in its field and copied.
      copied = false;
    }
  }
</script>

<PageHeader title="Your account" description="Your details, how you log in, and the tokens that programs use." />

<div class="grid max-w-3xl gap-6">
  {#if profile.fields.length}
    <Card.Root>
      <Card.Header>
        <Card.Title><h2 class="m-0 text-base font-semibold">Your details</h2></Card.Title>
      </Card.Header>
      <Card.Content>
        <form class="grid max-w-none gap-5" onsubmit={saveDetails}>
          {#each profile.fields as field (field.name)}
            <FieldInput
              {field}
              media={[]}
              content={profile.content}
              bind:values={details.fields[field.name]}
              error={saved[`fields.${field.name}`]}
            />
          {/each}
          <FormActions>
            <Button type="submit" disabled={savingDetails}>Save details</Button>
          </FormActions>
        </form>
      </Card.Content>
    </Card.Root>
  {/if}

  <Card.Root>
    <Card.Header>
      <Card.Title><h2 class="m-0 text-base font-semibold">Email address</h2></Card.Title>
      <Card.Description>
        {#if email}Your address is <strong class="text-foreground font-medium break-all">{email}</strong>.{:else}You
          have no email address yet.{/if}
        We send links to reset your password here.
      </Card.Description>
    </Card.Header>
    <Card.Content>
      {#if emailNotice}<Notice variant="success" class="mt-0">{emailNotice}</Notice>{/if}
      <form class="grid max-w-none gap-5" onsubmit={changeEmail}>
        <div class="grid items-start gap-5 sm:grid-cols-2">
          <Field label="New email address" error={emailChange.errors.email} required>
            {#snippet children(props)}
              <Input {...props} type="email" name="email" autocomplete="email" bind:value={emailChange.email} />
            {/snippet}
          </Field>
          <PasswordField
            label="Your password"
            name="password"
            autocomplete="current-password"
            required
            error={emailChange.errors.password}
            bind:value={emailChange.password}
          />
        </div>
        <FormActions>
          <Button type="submit" disabled={emailChange.processing}>Change email address</Button>
        </FormActions>
      </form>
    </Card.Content>
  </Card.Root>

  <Card.Root>
    <Card.Header>
      <Card.Title><h2 class="m-0 text-base font-semibold">Change your password</h2></Card.Title>
      <Card.Description>Changing your password logs you out everywhere else.</Card.Description>
    </Card.Header>
    <Card.Content>
      <form class="grid max-w-none gap-5" onsubmit={changePassword}>
        <div class="grid items-start gap-5 sm:grid-cols-2">
          <PasswordField
            label="Current password"
            name="current"
            autocomplete="current-password"
            required
            error={password.errors.current}
            bind:value={password.current}
          />
          <PasswordField
            label="New password"
            name="new"
            autocomplete="new-password"
            description="At least 8 characters."
            required
            error={password.errors.new}
            bind:value={password.new}
          />
        </div>
        <FormActions>
          <Button type="submit" disabled={password.processing}>Change password</Button>
        </FormActions>
      </form>
    </Card.Content>
  </Card.Root>

  <Card.Root>
    <Card.Header>
      <Card.Title><h2 class="m-0 text-base font-semibold">Two-factor login</h2></Card.Title>
      <Card.Description>
        A code from an app on your phone, as well as your password, keeps your account safe even if
        someone learns the password.
      </Card.Description>
    </Card.Header>
    <Card.Content>
      <div>
        <Link href="/user/account/two-factor" data-slot="button" class={buttonVariants({ variant: 'outline' })}>
          <ShieldCheck aria-hidden="true" />Set up or change two-factor login
        </Link>
      </div>
    </Card.Content>
  </Card.Root>

  {#if providers.length}
    <Card.Root>
      <Card.Header>
        <Card.Title><h2 class="m-0 text-base font-semibold">Other ways to log in</h2></Card.Title>
        <Card.Description>Log in with an account you already have elsewhere.</Card.Description>
      </Card.Header>
      <Card.Content>
        <ul class="m-0 grid list-none divide-y rounded-lg border p-0">
          {#each providers as provider (provider.id)}
            <li class="flex flex-wrap items-center gap-x-3 gap-y-2 px-4 py-3">
              <span class="font-medium">{provider.label}</span>
              {#if provider.linked}
                <Badge variant="secondary">Linked</Badge>
              {:else}
                <Badge variant="outline">Not linked</Badge>
              {/if}
              <span class="flex-1"></span>
              {#if provider.linked}
                <Button
                  variant="outline"
                  size="sm"
                  onclick={() => router.post(`/user/account/sso/${provider.id}/unlink`)}
                >
                  Unlink<span class="sr-only"> {provider.label}</span>
                </Button>
              {:else}
                <!-- A plain link: the provider's page is another website. -->
                <a
                  href={`/user/account/sso/${provider.id}`}
                  data-slot="button"
                  class={buttonVariants({ variant: 'outline', size: 'sm' })}
                  >Link<span class="sr-only"> {provider.label}</span></a
                >
              {/if}
            </li>
          {/each}
        </ul>
      </Card.Content>
    </Card.Root>
  {/if}

  <Card.Root>
    <Card.Header>
      <Card.Title><h2 class="m-0 text-base font-semibold">Access tokens</h2></Card.Title>
      <Card.Description>
        Programs can use a token to do what you can do, through the site's
        <a href="/api/v1/openapi.json">API</a>. Keep tokens as safe as your password.
      </Card.Description>
    </Card.Header>
    <Card.Content class="gap-6">
      {#if created}
        <Notice variant="success" title="Copy your new token now. It will not be shown again." class="my-0">
          <div class="mt-1 flex flex-wrap items-center gap-2">
            <Input
              type="text"
              readonly
              aria-label="New token"
              value={created}
              class="min-w-0 flex-1 basis-56 font-mono text-xs"
              onfocus={(event) => event.currentTarget.select()}
            />
            <Button variant="outline" size="sm" onclick={copyToken}>
              {#if copied}<Check aria-hidden="true" />Copied{:else}<Copy aria-hidden="true" />Copy token{/if}
            </Button>
          </div>
          <p class="sr-only" aria-live="polite">{copied ? 'The token is copied.' : ''}</p>
        </Notice>
      {/if}
      {#if tokens.length}
        <TableCard caption="Your access tokens" hideCaption stacked class="shadow-none">
          <thead>
            <tr>
              <th scope="col">Name</th>
              <th scope="col">Can</th>
              <th scope="col">Last used</th>
              <th scope="col">Expires</th>
              <th scope="col"><span class="sr-only">Actions</span></th>
            </tr>
          </thead>
          <tbody>
            {#each tokens as token (token.id)}
              <tr>
                <th scope="row" class="font-medium">{token.name}</th>
                <td data-label="Can">
                  <Badge variant={token.readOnly ? 'outline' : 'secondary'}
                    >{token.readOnly ? 'Read' : 'Read and change'}</Badge
                  >
                </td>
                <td data-label="Last used">{token.lastUsed ? formatDate(token.lastUsed) : 'Never'}</td>
                <td data-label="Expires">{formatDate(token.expires)}</td>
                <td class="text-right">
                  <ConfirmDialog
                    title="Delete the token “{token.name}”?"
                    description="Programs that use it stop working at once."
                    confirmLabel="Delete token"
                    destructive
                    onconfirm={() => remove(token)}
                  >
                    {#snippet trigger(props)}
                      <Button {...props} variant="ghost" size="sm" class="text-destructive">
                        Delete<span class="sr-only"> the token {token.name}</span>
                      </Button>
                    {/snippet}
                  </ConfirmDialog>
                </td>
              </tr>
            {/each}
          </tbody>
        </TableCard>
      {:else}
        <EmptyState
          icon={KeyRound}
          title="You have no access tokens."
          description="Make one below when a program needs to work with the site for you."
        />
      {/if}

      <form id="token-form" class="grid max-w-none gap-5" onsubmit={create}>
        <h3 class="m-0 text-sm font-semibold">Create a token</h3>
        <div class="grid items-start gap-5 sm:grid-cols-[1fr_12rem]">
          <Field label="What it is for" description="For example, “Mobile app”." error={errors.name}>
            {#snippet children(props)}
              <Input {...props} type="text" name="name" autocomplete="off" bind:value={form.name} />
            {/snippet}
          </Field>
          <Field label="Works for">
            {#snippet children(props)}
              <NativeSelect {...props} bind:value={form.days} class="w-full">
                {#each days as number (number)}<NativeSelectOption value={number}>{number} days</NativeSelectOption>{/each}
              </NativeSelect>
            {/snippet}
          </Field>
        </div>
        <label class="flex items-center gap-3 text-sm">
          <Checkbox bind:checked={form.read_only} />
          Can only read
        </label>
        <FormActions>
          <Button type="submit" disabled={creating}>Create token</Button>
        </FormActions>
      </form>
    </Card.Content>
  </Card.Root>

  {#if canClose}
    <Card.Root class="ring-destructive/40">
      <Card.Header>
        <Card.Title><h2 class="m-0 text-base font-semibold">Close your account</h2></Card.Title>
        <Card.Description>
          This deletes your account, your tokens and your profile. What you wrote stays on the site,
          without your name. It cannot be undone.
        </Card.Description>
      </Card.Header>
      <Card.Content>
        <form class="grid max-w-none gap-5" onsubmit={(event) => event.preventDefault()}>
          <PasswordField
            label="Your password"
            name="password"
            autocomplete="current-password"
            description="To be sure it is you."
            error={closing.errors.password}
            bind:value={closing.password}
            class="sm:max-w-sm"
          />
          <FormActions>
            <ConfirmDialog
              title="Close your account?"
              description="Your account, your tokens and your profile are deleted, and you are logged out. What you wrote stays on the site, without your name. This cannot be undone."
              triggerLabel="Close my account"
              confirmLabel="Close my account"
              destructive
              disabled={closing.processing}
              onconfirm={close}
            />
          </FormActions>
        </form>
      </Card.Content>
    </Card.Root>
  {/if}
</div>
