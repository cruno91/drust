<script lang="ts">
  import Title from '../lib/Title.svelte';
  import { router, useForm } from '@inertiajs/svelte';
  import Field from '../lib/Field.svelte';
  import type { Role } from '../lib/types';

  interface Props {
    permissions: { id: string; title: string; restricted: boolean }[];
    roles: Role[];
  }
  let { permissions, roles }: Props = $props();
  const form = useForm({ id: '', label: '' });

  function set(role: string, permission: string, granted: boolean) {
    router.post('/admin/permissions', { role, permission, granted }, { preserveScroll: true });
  }

  function remove(role: Role) {
    if (confirm(`Delete the role “${role.label}”? People who have it will lose its permissions.`)) {
      router.post(`/admin/roles/${role.id}/delete`);
    }
  }

  function create(event: SubmitEvent) {
    event.preventDefault();
    form.post('/admin/roles', { onSuccess: () => form.reset() });
  }
</script>

<Title text="Permissions" />

<h1>Permissions</h1>
<p class="muted">Changes apply immediately. Everyone who is logged in has the authenticated role.</p>
<div class="scroll">
  <table>
    <thead>
      <tr>
        <th>Permission</th>
        {#each roles as role (role.id)}
          <th>
            {role.label}
            {#if !role.isBuiltIn && !role.isAdmin}
              <button class="plain" onclick={() => remove(role)} aria-label={`Delete ${role.label}`}>
                Delete
              </button>
            {/if}
          </th>
        {/each}
      </tr>
    </thead>
    <tbody>
      {#each permissions as permission (permission.id)}
        <tr>
          <th scope="row">
            {permission.title}
            {#if permission.restricted}<span class="warning">Trusted roles only</span>{/if}
          </th>
          {#each roles as role (role.id)}
            <td>
              <input
                type="checkbox"
                aria-label={`${role.label}: ${permission.title}`}
                checked={role.isAdmin || role.permissions.includes(permission.id)}
                disabled={role.isAdmin}
                onchange={(event) => set(role.id, permission.id, event.currentTarget.checked)}
              />
            </td>
          {/each}
        </tr>
      {/each}
    </tbody>
  </table>
</div>

<h2>Add a role</h2>
<form onsubmit={create}>
  <Field label="Name" error={form.errors.label}>
    <input type="text" bind:value={form.label} />
  </Field>
  <Field label="ID" error={form.errors.id}>
    <input type="text" placeholder="editor" bind:value={form.id} />
  </Field>
  <button disabled={form.processing}>Add role</button>
</form>
