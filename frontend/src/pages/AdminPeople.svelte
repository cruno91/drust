<script lang="ts">
  import { untrack } from 'svelte';
  import Title from '../lib/Title.svelte';
  import { Link, router, useForm } from '@inertiajs/svelte';
  import Field from '../lib/Field.svelte';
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

  function find(event: SubmitEvent) {
    event.preventDefault();
    router.get('/admin/people', query.trim() ? { q: query.trim() } : {});
  }

  const pageUrl = (number: number) =>
    `/admin/people?${new URLSearchParams({ ...(search ? { q: search } : {}), page: String(number) })}`;
  const assignable = $derived(roles.filter((role) => !role.isBuiltIn));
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
    if (confirm(`Remove two-factor login for ${user.name}? They can set it up again.`)) {
      router.post(`/admin/people/${user.id}/two-factor/reset`, {}, { preserveScroll: true });
    }
  }

  function setRole(user: Person, role: string, granted: boolean) {
    const others = user.roles.filter((id) => id !== role);
    update(user, { roles: granted ? [...others, role] : others });
  }

  function create(event: SubmitEvent) {
    event.preventDefault();
    form.post(`/admin/people${here()}`, { onSuccess: () => form.reset() });
  }
</script>

<Title text="People" />

<h1>People</h1>
<p>
  <Link href="/admin/people/settings">Account settings</Link> ·
  <Link href="/admin/people/sso">Single sign-on</Link>
</p>
{#if waiting.length}
  <h2>Waiting for approval</h2>
  <ul class="plain">
    {#each waiting as user (user.id)}
      <li class="row">
        <span>{user.name} ({user.email})</span>
        <button onclick={() => update(user, { active: true })}>Approve</button>
      </li>
    {/each}
  </ul>
  {#if waitingTotal > waiting.length}
    <p class="muted">Showing {waiting.length} of {waitingTotal}. The others follow once these are done.</p>
  {/if}
{/if}
<form class="row" role="search" onsubmit={find}>
  <label>
    Search by name or email address
    <input type="search" bind:value={query} />
  </label>
  <button class="secondary">Search</button>
</form>
<p class="muted">
  {total === 1 ? '1 person' : `${total} people`}{search ? ` match “${search}”` : ''}
</p>
<div class="scroll">
  <table class="stacked">
    <thead><tr><th>Name</th><th>Email address</th><th>Roles</th><th>Can log in</th><th>Two-factor login</th></tr></thead>
    <tbody>
      {#each users as user (user.id)}
        <tr>
          <th scope="row">
            <Link href={`/admin/people/${user.id}`}>{user.name}</Link>{user.isSelf ? ' (you)' : ''}
            {#if user.unverified}<span class="muted">Not confirmed yet</span>{/if}
          </th>
          <td data-label="Email address">{user.email ?? ''}</td>
          <td data-label="Roles">
            {#if user.unverified}
              <span class="muted">Roles can be given once the account is confirmed.</span>
            {/if}
            {#each user.unverified ? [] : assignable as role (role.id)}
              <label class="check">
                <input
                  type="checkbox"
                  checked={user.roles.includes(role.id)}
                  disabled={user.isSelf || !canAssignRoles}
                  onchange={(event) => setRole(user, role.id, event.currentTarget.checked)}
                />
                {role.label}
              </label>
            {/each}
          </td>
          <td data-label="Can log in">
            <input
              type="checkbox"
              aria-label={`${user.name} can log in`}
              checked={user.active}
              disabled={user.isSelf}
              onchange={(event) => update(user, { active: event.currentTarget.checked })}
            />
          </td>
          <td data-label="Two-factor login">
            {#if user.twoFactor}
              On
              {#if !user.isSelf}
                <button
                  class="secondary"
                  aria-label={`Remove two-factor login for ${user.name}`}
                  onclick={() => resetTwoFactor(user)}
                >
                  Remove
                </button>
              {/if}
            {:else}
              <span class="muted">Off</span>
            {/if}
          </td>
        </tr>
      {/each}
    </tbody>
  </table>
</div>
{#if pages > 1}
  <nav class="row" aria-label="Pages">
    {#if page > 1}<Link href={pageUrl(page - 1)}>Previous</Link>{/if}
    <span>Page {page} of {pages}</span>
    {#if page < pages}<Link href={pageUrl(page + 1)}>Next</Link>{/if}
  </nav>
{/if}

<h2>Add a person</h2>
<form onsubmit={create}>
  <Field label="Name" error={form.errors.name}>
    <input type="text" autocomplete="off" bind:value={form.name} />
  </Field>
  <Field label="Email address (optional)" error={form.errors.email}>
    <input type="email" autocomplete="off" bind:value={form.email} />
  </Field>
  <Field label="Password" error={form.errors.password}>
    <input type="password" autocomplete="new-password" bind:value={form.password} />
  </Field>
  <button disabled={form.processing}>Add person</button>
</form>
