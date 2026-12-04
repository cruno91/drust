<script lang="ts">
  import Title from '../lib/Title.svelte';
  import { router, useForm } from '@inertiajs/svelte';
  import Field from '../lib/Field.svelte';
  import type { Role } from '../lib/types';

  interface Person {
    id: number;
    name: string;
    active: boolean;
    roles: string[];
    isSelf: boolean;
  }
  interface Props {
    users: Person[];
    roles: Role[];
    canAssignRoles: boolean;
  }
  let { users, roles, canAssignRoles }: Props = $props();
  const assignable = $derived(roles.filter((role) => !role.isBuiltIn));
  const form = useForm({ name: '', password: '' });

  function update(user: Person, change: { active?: boolean; roles?: string[] }) {
    router.post(`/admin/people/${user.id}`, change, { preserveScroll: true });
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
<div class="scroll">
  <table>
    <thead><tr><th>Name</th><th>Roles</th><th>Can log in</th></tr></thead>
    <tbody>
      {#each users as user (user.id)}
        <tr>
          <th scope="row">{user.name}{user.isSelf ? ' (you)' : ''}</th>
          <td>
            {#each assignable as role (role.id)}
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
  <Field label="Password" error={form.errors.password}>
    <input type="password" autocomplete="new-password" bind:value={form.password} />
  </Field>
  <button disabled={form.processing}>Add person</button>
</form>
