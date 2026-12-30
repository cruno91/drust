<script lang="ts">
  import { router, useForm } from '@inertiajs/svelte';
  import Trash from '@lucide/svelte/icons/trash-2';
  import { Badge } from '$lib/components/ui/badge';
  import { Button } from '$lib/components/ui/button';
  import * as Card from '$lib/components/ui/card';
  import { Checkbox } from '$lib/components/ui/checkbox';
  import { Input } from '$lib/components/ui/input';
  import { ConfirmDialog, Field, FormActions, PageHeader, TableCard } from '$lib/ui';
  import type { Role } from '../lib/types';

  interface Permission {
    id: string;
    title: string;
    restricted: boolean;
    /** The label of the module that defines it. */
    module: string;
  }
  interface Props {
    permissions: Permission[];
    roles: Role[];
  }
  let { permissions, roles }: Props = $props();
  const form = useForm({ id: '', label: '' });

  /** The permissions of each module, in the order the server sent them. */
  const modules = $derived.by(() => {
    const groups: { module: string; permissions: Permission[] }[] = [];
    for (const permission of permissions) {
      const last = groups.at(-1);
      if (last?.module === permission.module) last.permissions.push(permission);
      else groups.push({ module: permission.module, permissions: [permission] });
    }
    return groups;
  });

  function set(role: string, permission: string, granted: boolean) {
    router.post('/admin/permissions', { role, permission, granted }, { preserveScroll: true });
  }

  function remove(role: Role) {
    router.post(`/admin/roles/${role.id}/delete`);
  }

  function create(event: SubmitEvent) {
    event.preventDefault();
    form.post('/admin/roles', { onSuccess: () => form.reset() });
  }
</script>

<PageHeader
  title="Permissions"
  description="What each role may do. Changes apply immediately. Everyone who is logged in has the authenticated role."
/>

<p class="text-muted-foreground mt-0 mb-4 flex flex-wrap items-center gap-2 text-sm">
  <Badge variant="outline" class="border-warning">Trusted roles only</Badge>
  marks permissions that give a lot of power: grant them only to people you trust.
</p>

<!-- Scrolls both ways inside the card, so that the roles and the permissions stay in view. -->
<TableCard caption="Permissions by role" hideCaption class="max-h-[75vh] overflow-auto">
  <thead>
    <tr>
      <th scope="col" class="bg-card sticky top-0 left-0 z-30 w-36 min-w-36 border-r align-bottom sm:w-auto sm:min-w-72">
        Permission
      </th>
      {#each roles as role (role.id)}
        <th scope="col" class="bg-card sticky top-0 z-20 min-w-24 text-center align-bottom">
          <span class="text-foreground block font-semibold">{role.label}</span>
          {#if !role.isBuiltIn && !role.isAdmin}
            <ConfirmDialog
              title="Delete the role “{role.label}”?"
              description="People who have it will lose its permissions. This cannot be undone."
              confirmLabel="Delete role"
              destructive
              onconfirm={() => remove(role)}
            >
              {#snippet trigger(props)}
                <Button
                  {...props}
                  variant="ghost"
                  size="icon-sm"
                  class="text-destructive mt-1"
                  aria-label="Delete {role.label}"
                >
                  <Trash aria-hidden="true" />
                </Button>
              {/snippet}
            </ConfirmDialog>
          {/if}
        </th>
      {/each}
    </tr>
  </thead>
  {#each modules as group (group.module)}
    <tbody>
      <tr>
        <th scope="rowgroup" colspan={roles.length + 1} class="bg-muted text-foreground">
          <span class="sticky left-3 inline-block text-xs font-semibold tracking-wide uppercase">{group.module}</span>
        </th>
      </tr>
      {#each group.permissions as permission (permission.id)}
        <tr class="hover:bg-muted/40">
          <th scope="row" class="bg-card sticky left-0 z-10 w-36 min-w-36 border-r font-normal sm:w-auto">
            <span class="block">{permission.title}</span>
            {#if permission.restricted}
              <Badge variant="outline" class="border-warning mt-1">Trusted roles only</Badge>
            {/if}
          </th>
          {#each roles as role (role.id)}
            <td class="text-center align-middle">
              <Checkbox
                aria-label="{role.label}: {permission.title}"
                checked={role.isAdmin || role.permissions.includes(permission.id)}
                disabled={role.isAdmin}
                onCheckedChange={(granted) => set(role.id, permission.id, granted)}
              />
            </td>
          {/each}
        </tr>
      {/each}
    </tbody>
  {/each}
</TableCard>
<p class="text-muted-foreground mt-2 text-sm">
  Roles that may do everything have every box ticked, and cannot be changed here.
</p>

<Card.Root class="mt-8 max-w-3xl">
  <Card.Header>
    <Card.Title><h2 class="m-0 text-base font-semibold">Add a role</h2></Card.Title>
  </Card.Header>
  <Card.Content>
    <form onsubmit={create} class="grid gap-5 max-w-none">
      <div class="grid items-start gap-5 sm:grid-cols-2">
        <Field label="Name" error={form.errors.label}>
          {#snippet children(props)}<Input {...props} type="text" bind:value={form.label} />{/snippet}
        </Field>
        <Field label="ID" description="Lowercase letters, digits and underscores." error={form.errors.id}>
          {#snippet children(props)}
            <Input {...props} type="text" placeholder="editor" autocomplete="off" bind:value={form.id} />
          {/snippet}
        </Field>
      </div>
      <FormActions>
        <Button type="submit" disabled={form.processing}>Add role</Button>
      </FormActions>
    </form>
  </Card.Content>
</Card.Root>
