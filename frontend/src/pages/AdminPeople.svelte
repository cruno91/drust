<script lang="ts">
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
    roles: Role[];
    canAssignRoles: boolean;
  }
  let { users, roles, canAssignRoles }: Props = $props();
  const waiting = $derived(users.filter((user) => user.awaitingApproval));
  const assignable = $derived(roles.filter((role) => !role.isBuiltIn));
  const form = useForm({ name: '', email: '', password: '' });

  function update(user: Person, change: { active?: boolean; roles?: string[] }) {
    router.post(`/admin/people/${user.id}`, change, { preserveScroll: true });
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
    form.post('/admin/people', { onSuccess: () => form.reset() });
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
{/if}
<div class="scroll">
  <table>
    <thead><tr><th>Name</th><th>Email address</th><th>Roles</th><th>Can log in</th><th>Two-factor login</th></tr></thead>
    <tbody>
      {#each users as user (user.id)}
        <tr>
          <th scope="row">
            {user.name}{user.isSelf ? ' (you)' : ''}
            {#if user.unverified}<span class="muted">Not confirmed yet</span>{/if}
          </th>
          <td>{user.email ?? ''}</td>
          <td>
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
          <td>
            <input
              type="checkbox"
              aria-label={`${user.name} can log in`}
              checked={user.active}
              disabled={user.isSelf}
              onchange={(event) => update(user, { active: event.currentTarget.checked })}
            />
          </td>
          <td>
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
