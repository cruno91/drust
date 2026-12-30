<script lang="ts">
  import { Link, router } from '@inertiajs/svelte';
  import * as Card from '$lib/components/ui/card';
  import { ConfirmDialog, Fieldset, Notice, PageHeader } from '$lib/ui';
  import type { Errors } from '../lib/types';

  interface Props {
    id: number;
    name: string;
    email: string | null;
    isSelf: boolean;
    /** How many pieces of content the person owns. */
    owned: number;
    /** Their profile fields, or nothing if you may not see them. */
    profile: { fields: { name: string; label: string; values: string[] }[] } | null;
    errors: Errors;
  }
  let { id, name, email, isSelf, owned, profile, errors }: Props = $props();

  // There is no default: the choice is made every time. With nothing owned,
  // there is nothing to choose.
  let chosen = $state<'keep' | 'delete' | ''>('');
  const content = $derived(owned === 0 ? 'keep' : chosen);
  const ownedText = $derived(owned === 1 ? '1 piece of content' : `${owned} pieces of content`);

  function remove() {
    if (content) router.post(`/admin/people/${id}/delete`, { content });
  }
</script>

<PageHeader title={name} breadcrumbs={[{ label: 'People', href: '/admin/people' }]} />

<div class="grid max-w-3xl gap-6">
  <Card.Root>
    <Card.Header>
      <Card.Title><h2 class="m-0 text-base font-semibold">Account</h2></Card.Title>
    </Card.Header>
    <Card.Content>
      <dl class="m-0 grid gap-3">
        <div class="grid gap-0.5 sm:grid-cols-[12rem_1fr] sm:gap-6">
          <dt class="text-muted-foreground">Name</dt>
          <dd class="m-0 font-medium">{name}{isSelf ? ' (you)' : ''}</dd>
        </div>
        <div class="grid gap-0.5 sm:grid-cols-[12rem_1fr] sm:gap-6">
          <dt class="text-muted-foreground">Email address</dt>
          <dd class="m-0 break-all">
            {#if email}{email}{:else}<span class="text-muted-foreground">No email address</span>{/if}
          </dd>
        </div>
        <div class="grid gap-0.5 sm:grid-cols-[12rem_1fr] sm:gap-6">
          <dt class="text-muted-foreground">Content</dt>
          <dd class="m-0">{owned === 0 ? 'Owns no content' : `Owns ${ownedText}`}</dd>
        </div>
      </dl>
      <p class="text-muted-foreground mt-4 mb-0 text-sm">
        Roles, logging in and two-factor login are changed on the <Link href="/admin/people">list of people</Link>.
      </p>
    </Card.Content>
  </Card.Root>

  {#if profile}
    <Card.Root>
      <Card.Header>
        <Card.Title><h2 class="m-0 text-base font-semibold">Profile</h2></Card.Title>
        <Card.Description>What they say about themselves on their account page.</Card.Description>
      </Card.Header>
      <Card.Content>
        {#if profile.fields.length}
          <dl class="m-0 grid gap-3">
            {#each profile.fields as field (field.name)}
              <div class="grid gap-0.5 sm:grid-cols-[12rem_1fr] sm:gap-6">
                <dt class="text-muted-foreground">{field.label}</dt>
                <dd class="m-0">
                  {#if field.values.length}
                    {#each field.values as value, index (index)}<span class="block break-words">{value}</span>{/each}
                  {:else}
                    <span class="text-muted-foreground">Not filled in</span>
                  {/if}
                </dd>
              </div>
            {/each}
          </dl>
        {:else}
          <p class="text-muted-foreground m-0">
            The site has no profile fields. Add them in <Link href="/admin/people/settings">account settings</Link>.
          </p>
        {/if}
      </Card.Content>
    </Card.Root>
  {/if}

  <Card.Root class="border-destructive/40 border">
    <Card.Header>
      <Card.Title><h2 class="m-0 text-base font-semibold">Delete the account</h2></Card.Title>
    </Card.Header>
    <Card.Content class="grid gap-4">
      {#if isSelf}
        <p class="text-muted-foreground m-0">
          You cannot delete your own account here. Close it on <Link href="/user/account">your account page</Link>.
        </p>
      {:else}
        {#if errors.delete}<Notice variant="error" class="my-0">{errors.delete}</Notice>{/if}
        <p class="m-0">
          Their sessions, tokens and waiting emails are deleted with the account.
          {owned === 0 ? 'They own no content.' : `They own ${ownedText}.`}
          Media they uploaded always stays.
        </p>
        {#if owned > 0}
          <Fieldset legend="What happens to their content" description="Choose before deleting.">
            <label class="flex items-center gap-3 text-sm">
              <input type="radio" name="content" value="keep" bind:group={chosen} />
              Keep it, without an owner
            </label>
            <label class="flex items-center gap-3 text-sm">
              <input type="radio" name="content" value="delete" bind:group={chosen} />
              Delete it with the account
            </label>
          </Fieldset>
        {/if}
        <div>
          <ConfirmDialog
            triggerLabel="Delete account"
            title="Delete the account of {name}?"
            description={content === 'delete'
              ? `Their ${ownedText} ${owned === 1 ? 'is' : 'are'} deleted with it. This cannot be undone.`
              : owned > 0
                ? `Their ${ownedText} ${owned === 1 ? 'stays' : 'stay'}, without an owner. This cannot be undone.`
                : 'This cannot be undone.'}
            confirmLabel="Delete account"
            destructive
            disabled={!content}
            onconfirm={remove}
          />
        </div>
      {/if}
    </Card.Content>
  </Card.Root>
</div>
