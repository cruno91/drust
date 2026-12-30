<script lang="ts">
  import { Link, router, useForm } from '@inertiajs/svelte';
  import KeyRound from '@lucide/svelte/icons/key-round';
  import Search from '@lucide/svelte/icons/search';
  import Settings from '@lucide/svelte/icons/settings';
  import UserPlus from '@lucide/svelte/icons/user-plus';
  import Users from '@lucide/svelte/icons/users';
  import { untrack } from 'svelte';
  import { Badge } from '$lib/components/ui/badge';
  import { Button, buttonVariants } from '$lib/components/ui/button';
  import * as Card from '$lib/components/ui/card';
  import { Checkbox } from '$lib/components/ui/checkbox';
  import { Input } from '$lib/components/ui/input';
  import { NativeSelect, NativeSelectOption } from '$lib/components/ui/native-select';
  import { Switch } from '$lib/components/ui/switch';
  import { ConfirmDialog, EmptyState, Field, FormActions, PageHeader, Pager, TableCard } from '$lib/ui';
  import type { Role } from '../lib/types';

  interface Person {
    id: number;
    name: string;
    email: string | null;
    active: boolean;
    awaitingApproval: boolean;
    unverified: boolean;
    roles: string[];
    twoFactor: boolean;
    isSelf: boolean;
  }
  interface Props {
    users: Person[];
    /** Everybody who waits for approval, whatever the page or the search. */
    waiting: Person[];
    waitingTotal: number;
    roles: Role[];
    canAssignRoles: boolean;
    total: number;
    page: number;
    pages: number;
    search: string;
  }
  let { users, waiting, waitingTotal, roles, canAssignRoles, total, page, pages, search }: Props = $props();
  let query = $state(untrack(() => search));
  /** Only on the page that is shown: the server searches by name and email address. */
  let role = $state('');

  function find(event: SubmitEvent) {
    event.preventDefault();
    router.get('/admin/people', query.trim() ? { q: query.trim() } : {});
  }

  const pageUrl = (number: number) =>
    `/admin/people?${new URLSearchParams({ ...(search ? { q: search } : {}), page: String(number) })}`;
  const assignable = $derived(roles.filter((role) => !role.isBuiltIn));
  const shown = $derived(role ? users.filter((user) => user.roles.includes(role)) : users);
  const roleLabel = (id: string) => roles.find((role) => role.id === id)?.label ?? id;
  const form = useForm({ name: '', email: '', password: '' });

  // Changes keep the search and the page that the list is on.
  const here = () => {
    const query = new URLSearchParams({
      ...(search ? { q: search } : {}),
      ...(page > 1 ? { page: String(page) } : {}),
    }).toString();
    return query ? `?${query}` : '';
  };

  function update(user: Person, change: { active?: boolean; roles?: string[] }) {
    router.post(`/admin/people/${user.id}${here()}`, change, { preserveScroll: true });
  }

  function resetTwoFactor(user: Person) {
    router.post(`/admin/people/${user.id}/two-factor/reset`, {}, { preserveScroll: true });
  }

  function setRole(user: Person, role: string, granted: boolean) {
    const others = user.roles.filter((id) => id !== role);
    update(user, { roles: granted ? [...others, role] : others });
  }

  function create(event: SubmitEvent) {
    event.preventDefault();
    form.post(`/admin/people${here()}`, { onSuccess: () => form.reset() });
  }

  const counted = $derived.by(() => {
    const people = total === 1 ? '1 person' : `${total} people`;
    const matching = search ? ` match “${search}”` : '';
    if (!role) return `${people}${matching}`;
    return `${shown.length} of the ${users.length} shown ${users.length === 1 ? 'has' : 'have'} the role ${roleLabel(role)}`;
  });
</script>

{#snippet status(user: Person)}
  {#if user.awaitingApproval}
    <Badge class="bg-warning text-warning-foreground">Waiting for approval</Badge>
  {:else if user.unverified}
    <Badge variant="outline">Not confirmed yet</Badge>
  {:else if user.active}
    <Badge class="bg-success text-success-foreground">Active</Badge>
  {:else}
    <Badge variant="destructive">Blocked</Badge>
  {/if}
{/snippet}

<PageHeader title="People" description="Everyone with an account, what they may do, and how they log in.">
  {#snippet actions()}
    <Link href="/admin/people/settings" data-slot="button" class={buttonVariants({ variant: 'outline' })}>
      <Settings aria-hidden="true" />Account settings
    </Link>
    <Link href="/admin/people/sso" data-slot="button" class={buttonVariants({ variant: 'outline' })}>
      <KeyRound aria-hidden="true" />Single sign-on
    </Link>
  {/snippet}
</PageHeader>

{#if waiting.length}
  <Card.Root class="border-warning mb-6 border">
    <Card.Header>
      <Card.Title><h2 class="m-0 text-base font-semibold">Waiting for approval</h2></Card.Title>
      <Card.Description>
        {waitingTotal === 1 ? '1 person has' : `${waitingTotal} people have`} confirmed their email address and
        cannot log in until you approve them.
      </Card.Description>
    </Card.Header>
    <Card.Content>
      <ul class="plain m-0 grid list-none divide-y p-0">
        {#each waiting as user (user.id)}
          <li class="flex flex-wrap items-center justify-between gap-x-4 gap-y-2 py-2">
            <span class="min-w-0">
              <Link href={`/admin/people/${user.id}`} class="font-medium">{user.name}</Link>
              <span class="text-muted-foreground block text-sm break-all">{user.email}</span>
            </span>
            <Button size="sm" onclick={() => update(user, { active: true })}>
              Approve<span class="sr-only"> {user.name}</span>
            </Button>
          </li>
        {/each}
      </ul>
      {#if waitingTotal > waiting.length}
        <p class="text-muted-foreground mt-3 mb-0 text-sm">
          Showing {waiting.length} of {waitingTotal}. The others follow once these are done.
        </p>
      {/if}
    </Card.Content>
  </Card.Root>
{/if}

<Card.Root class="mb-4" size="sm">
  <Card.Content>
    <form role="search" aria-label="Find people" onsubmit={find} class="flex flex-wrap items-end gap-3 max-w-none">
      <Field label="Search by name or email address" class="min-w-0 flex-1 basis-64">
        {#snippet children(props)}<Input {...props} type="search" bind:value={query} />{/snippet}
      </Field>
      <Field label="Role" class="w-full sm:w-48">
        {#snippet children(props)}
          <NativeSelect {...props} bind:value={role} class="w-full">
            <NativeSelectOption value="">Any role</NativeSelectOption>
            {#each assignable as choice (choice.id)}
              <NativeSelectOption value={choice.id}>{choice.label}</NativeSelectOption>
            {/each}
          </NativeSelect>
        {/snippet}
      </Field>
      <Button type="submit" variant="secondary"><Search aria-hidden="true" />Search</Button>
    </form>
  </Card.Content>
</Card.Root>

<p class="text-muted-foreground mt-0 mb-3 text-sm" role="status">{counted}</p>

{#if shown.length === 0}
  <EmptyState
    icon={Users}
    title={search || role ? 'Nobody matches.' : 'Nobody has an account yet.'}
    description={search ? 'Try part of the name, or the email address.' : undefined}
  />
{:else}
  <TableCard caption="People" hideCaption stacked>
    <thead>
      <tr>
        <th scope="col">Name</th>
        <th scope="col">Status</th>
        <th scope="col">Roles</th>
        <th scope="col">Can log in</th>
        <th scope="col">Two-factor login</th>
      </tr>
    </thead>
    <tbody>
      {#each shown as user (user.id)}
        <tr>
          <th scope="row" class="min-w-44">
            <Link href={`/admin/people/${user.id}`}>{user.name}</Link>{#if user.isSelf}{' '}<span
                class="text-muted-foreground font-normal">(you)</span
              >{/if}
            <span class="text-muted-foreground block text-sm font-normal break-all">{user.email ?? 'No email address'}</span>
          </th>
          <td data-label="Status">{@render status(user)}</td>
          <td data-label="Roles">
            {#if user.unverified}
              <span class="text-muted-foreground text-sm">Roles can be given once the account is confirmed.</span>
            {:else if assignable.length === 0}
              <span class="text-muted-foreground text-sm">No roles to give.</span>
            {:else}
              <fieldset class="m-0 grid gap-1.5 border-0 p-0">
                <legend class="sr-only">Roles of {user.name}</legend>
                {#each assignable as choice (choice.id)}
                  <label class="flex items-center gap-2 text-sm whitespace-nowrap">
                    <Checkbox
                      checked={user.roles.includes(choice.id)}
                      disabled={user.isSelf || !canAssignRoles}
                      onCheckedChange={(on) => setRole(user, choice.id, on)}
                    />
                    {choice.label}
                  </label>
                {/each}
              </fieldset>
            {/if}
          </td>
          <td data-label="Can log in">
            <Switch
              aria-label="{user.name} can log in"
              checked={user.active}
              disabled={user.isSelf}
              onCheckedChange={(on) => update(user, { active: on })}
            />
          </td>
          <td data-label="Two-factor login">
            <span class="flex flex-wrap items-center gap-2">
              {#if user.twoFactor}
                <Badge variant="secondary">On</Badge>
                {#if !user.isSelf}
                  <ConfirmDialog
                    title="Remove two-factor login for {user.name}?"
                    description="They log in with their password alone until they set it up again."
                    confirmLabel="Remove two-factor login"
                    destructive
                    onconfirm={() => resetTwoFactor(user)}
                  >
                    {#snippet trigger(props)}
                      <Button {...props} variant="outline" size="sm" aria-label="Remove two-factor login for {user.name}">
                        Remove
                      </Button>
                    {/snippet}
                  </ConfirmDialog>
                {/if}
              {:else}
                <Badge variant="outline">Off</Badge>
              {/if}
            </span>
          </td>
        </tr>
      {/each}
    </tbody>
  </TableCard>
{/if}
<Pager {page} {pages} href={pageUrl} label="Pages of people" />

<Card.Root class="mt-8 max-w-3xl">
  <Card.Header>
    <Card.Title><h2 class="m-0 text-base font-semibold">Add a person</h2></Card.Title>
    <Card.Description>They can log in at once with this name and password.</Card.Description>
  </Card.Header>
  <Card.Content>
    <form onsubmit={create} class="grid gap-5 max-w-none">
      <div class="grid items-start gap-5 sm:grid-cols-2">
        <Field label="Name" required error={form.errors.name}>
          {#snippet children(props)}
            <Input {...props} type="text" autocomplete="off" bind:value={form.name} />
          {/snippet}
        </Field>
        <Field label="Email address (optional)" error={form.errors.email}>
          {#snippet children(props)}
            <Input {...props} type="email" autocomplete="off" bind:value={form.email} />
          {/snippet}
        </Field>
        <Field label="Password" required error={form.errors.password}>
          {#snippet children(props)}
            <Input {...props} type="password" autocomplete="new-password" bind:value={form.password} />
          {/snippet}
        </Field>
      </div>
      <FormActions>
        <Button type="submit" disabled={form.processing}><UserPlus aria-hidden="true" />Add person</Button>
      </FormActions>
    </form>
  </Card.Content>
</Card.Root>
