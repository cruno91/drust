<script lang="ts">
  import { router, useForm } from '@inertiajs/svelte';
  import KeyRound from '@lucide/svelte/icons/key-round';
  import Pencil from '@lucide/svelte/icons/pencil';
  import { tick } from 'svelte';
  import { Badge } from '$lib/components/ui/badge';
  import { Button } from '$lib/components/ui/button';
  import * as Card from '$lib/components/ui/card';
  import { Checkbox } from '$lib/components/ui/checkbox';
  import { Input } from '$lib/components/ui/input';
  import { ConfirmDialog, EmptyState, Field, FormActions, Notice, PageHeader } from '$lib/ui';
  import type { Errors } from '../lib/types';

  interface Provider {
    id: string;
    label: string;
    issuer: string;
    clientId: string;
    hasSecret: boolean;
    enabled: boolean;
    linkByEmail: boolean;
    callback: string;
  }
  interface Props {
    providers: Provider[];
    secretKeySet: boolean;
    callbackBase: string;
    errors: Errors;
  }
  let { providers, secretKeySet, callbackBase, errors }: Props = $props();

  const form = useForm({
    id: '',
    label: '',
    issuer: '',
    clientId: '',
    clientSecret: '',
    enabled: true,
    linkByEmail: false,
  });
  let editing = $state<string | null>(null);
  let formCard = $state<HTMLElement | null>(null);

  async function edit(provider: Provider) {
    form.id = provider.id;
    form.label = provider.label;
    form.issuer = provider.issuer;
    form.clientId = provider.clientId;
    form.clientSecret = '';
    form.enabled = provider.enabled;
    form.linkByEmail = provider.linkByEmail;
    editing = provider.id;
    // Take keyboard and screen reader users to the form they now edit.
    await tick();
    formCard?.querySelector<HTMLElement>('h2')?.focus();
  }

  function clear() {
    form.reset();
    editing = null;
  }

  function save(event: SubmitEvent) {
    event.preventDefault();
    form.post('/admin/people/sso', { onSuccess: clear });
  }

  function remove(provider: Provider) {
    router.post(`/admin/people/sso/${provider.id}/delete`);
  }
</script>

<PageHeader
  title="Single sign-on"
  breadcrumbs={[{ label: 'People', href: '/admin/people' }]}
  description="People can log in with an account from an OpenID Connect provider, such as Google, Microsoft, Okta or Keycloak."
/>

<p class="text-muted-foreground mt-0 mb-6 max-w-prose text-sm">
  Their own account is linked by a confirmed email address, or by linking it from their account page.
  The provider's own second step applies, so they are not asked for a code here.
</p>

{#if !secretKeySet}
  <Notice variant="error">Set SECRET_KEY on the server before adding a provider. It protects the client secrets.</Notice>
{/if}

<section aria-labelledby="providers" class="grid gap-3">
  <h2 id="providers" class="m-0 text-lg font-semibold">Providers</h2>
  {#if providers.length}
    <ul class="plain m-0 grid list-none gap-3 p-0">
      {#each providers as provider (provider.id)}
        <li>
          <Card.Root size="sm">
            <Card.Header>
              <Card.Title>
                <h3 class="m-0 flex flex-wrap items-center gap-2 text-base font-semibold">
                  {provider.label}
                  {#if provider.enabled}
                    <Badge class="bg-success text-success-foreground">On the login page</Badge>
                  {:else}
                    <Badge variant="outline">Turned off</Badge>
                  {/if}
                  {#if provider.linkByEmail}<Badge variant="secondary">Links by email</Badge>{/if}
                </h3>
              </Card.Title>
              <Card.Description class="break-all">{provider.issuer}</Card.Description>
            </Card.Header>
            <Card.Content class="grid gap-1">
              <p class="m-0 text-sm">Redirect address to register at the provider:</p>
              <code class="bg-muted rounded-md px-2 py-1 text-xs break-all">{provider.callback}</code>
            </Card.Content>
            <Card.Footer class="flex-wrap gap-2">
              <Button variant="outline" onclick={() => edit(provider)}>
                <Pencil aria-hidden="true" />Edit<span class="sr-only"> {provider.label}</span>
              </Button>
              <ConfirmDialog
                title="Delete {provider.label}?"
                description="Everyone's link to it is removed. People who only logged in with it need another way in."
                confirmLabel="Delete provider"
                destructive
                onconfirm={() => remove(provider)}
              >
                {#snippet trigger(props)}
                  <Button {...props} variant="destructive" aria-label="Delete {provider.label}">Delete</Button>
                {/snippet}
              </ConfirmDialog>
            </Card.Footer>
          </Card.Root>
        </li>
      {/each}
    </ul>
  {:else}
    <EmptyState
      icon={KeyRound}
      title="No providers yet."
      description="Add one below. People keep logging in with their password as well."
    />
  {/if}
</section>

<div bind:this={formCard} class="mt-10 max-w-3xl">
  <Card.Root>
    <Card.Header>
      <Card.Title>
        <h2 tabindex="-1" class="m-0 text-base font-semibold outline-none">
          {editing ? `Change ${form.label || editing}` : 'Add a provider'}
        </h2>
      </Card.Title>
      <Card.Description>
        Register this site at the provider first. Its redirect address is <code class="text-xs break-all"
          >{callbackBase}</code
        > followed by the ID below and <code class="text-xs">/callback</code>. Saving with the ID of a provider that exists
        changes it.
      </Card.Description>
    </Card.Header>
    <Card.Content>
      <form onsubmit={save} class="grid gap-5 max-w-none">
        {#if errors.form}<Notice variant="error" class="my-0">{errors.form}</Notice>{/if}
        <div class="grid items-start gap-5 sm:grid-cols-2">
          <Field label="ID" description="Letters, digits, - and _." required error={errors.id}>
            {#snippet children(props)}<Input {...props} type="text" bind:value={form.id} />{/snippet}
          </Field>
          <Field label="Name on the button" required error={errors.label}>
            {#snippet children(props)}<Input {...props} type="text" bind:value={form.label} />{/snippet}
          </Field>
        </div>
        <Field
          label="Address of the provider"
          description="Changing this address unlinks everyone who signed in through this provider. They can link again from their account."
          required
          error={errors.issuer}
        >
          {#snippet children(props)}
            <Input {...props} type="url" placeholder="https://accounts.example.com" bind:value={form.issuer} />
          {/snippet}
        </Field>
        <div class="grid items-start gap-5 sm:grid-cols-2">
          <Field label="Client ID" required error={errors.clientId}>
            {#snippet children(props)}
              <Input {...props} type="text" autocomplete="off" bind:value={form.clientId} />
            {/snippet}
          </Field>
          <Field
            label="Client secret"
            description={editing ? 'Leave empty to keep the saved one.' : undefined}
            error={errors.clientSecret}
          >
            {#snippet children(props)}
              <Input {...props} type="password" autocomplete="off" bind:value={form.clientSecret} />
            {/snippet}
          </Field>
        </div>
        <div class="grid gap-3">
          <label class="flex items-start gap-3 text-sm">
            <Checkbox class="mt-0.5" bind:checked={form.enabled} />
            Offer this on the login page
          </label>
          <div class="grid gap-1">
            <label class="flex items-start gap-3 text-sm">
              <Checkbox class="mt-0.5" bind:checked={form.linkByEmail} aria-describedby="link-by-email-help" />
              Link existing accounts by verified email
            </label>
            <p id="link-by-email-help" class="text-muted-foreground m-0 pl-7 text-sm">
              Anyone the provider says owns an email address can sign in to the local account with that
              address, so only turn this on for providers that verify email properly.
            </p>
          </div>
        </div>
        <FormActions>
          <Button type="submit" disabled={form.processing || !secretKeySet}>Save provider</Button>
          {#if editing}<Button variant="ghost" onclick={clear}>Cancel</Button>{/if}
        </FormActions>
      </form>
    </Card.Content>
  </Card.Root>
</div>
