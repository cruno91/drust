<script lang="ts">
  import { Link, router } from '@inertiajs/svelte';
  import MenuIcon from '@lucide/svelte/icons/menu';
  import Plus from '@lucide/svelte/icons/plus';
  import { tick, untrack } from 'svelte';
  import { Button } from '$lib/components/ui/button';
  import * as Card from '$lib/components/ui/card';
  import { Input } from '$lib/components/ui/input';
  import { EmptyState, Field, FormActions, Notice, PageHeader, TableCard } from '$lib/ui';
  import type { Menu } from '../lib/menus';
  import { followsName, machineName } from '../lib/structure';
  import type { Errors } from '../lib/types';

  let { menus, errors }: { menus: Menu[]; errors: Errors } = $props();
  let id = $state('');
  let label = $state('');

  // The form opens on demand, and stays open while it has errors.
  let adding = $state(untrack(() => Object.keys(errors).length > 0));
  $effect(() => {
    if (Object.keys(errors).length) adding = true;
  });
  let section = $state<HTMLElement | null>(null);

  async function add() {
    adding = true;
    await tick();
    section?.scrollIntoView({ block: 'start' });
    section?.querySelector<HTMLElement>('input')?.focus({ preventScroll: true });
  }

  function rename(value: string) {
    if (followsName(id, label)) id = machineName(value);
    label = value;
  }

  function create(event: SubmitEvent) {
    event.preventDefault();
    router.post('/admin/menus', { original: null, changed: { id, label, links: [] } });
  }

  /** How many links a menu has, with the ones below others. */
  const count = (menu: Menu) => menu.links.reduce((total, link) => total + 1 + link.children.length, 0);
</script>

{#snippet addButton()}
  <Button onclick={add} aria-expanded={adding}><Plus aria-hidden="true" />Add menu</Button>
{/snippet}

<PageHeader
  title="Menus"
  description="Lists of links, such as the main menu or the links in the footer. Show one on the site with a block."
  actions={addButton}
/>

{#if menus.length}
  <TableCard caption="Menus" hideCaption stacked>
    <thead>
      <tr><th scope="col">Menu</th><th scope="col">ID</th><th scope="col">Links</th></tr>
    </thead>
    <tbody>
      {#each menus as menu (menu.id)}
        {const links = $derived(count(menu))}
        <tr>
          <th scope="row" data-label="Menu" class="font-normal">
            <Link href={`/admin/menus/${menu.id}`} class="font-medium">{menu.label}</Link>
          </th>
          <td data-label="ID" class="text-muted-foreground font-mono text-xs">{menu.id}</td>
          <td data-label="Links" class="text-muted-foreground">{links === 1 ? '1 link' : `${links} links`}</td>
        </tr>
      {/each}
    </tbody>
  </TableCard>
{:else}
  <EmptyState icon={MenuIcon} title="No menus yet" description="Add one, then show it on the site with a block." />
{/if}

{#if adding}
  <section bind:this={section} aria-labelledby="add-menu-heading" class="mt-10">
    <Card.Root>
      <Card.Header>
        <h2 id="add-menu-heading" class="m-0 text-lg font-semibold">Add a menu</h2>
        <Card.Description>You add its links on the next page.</Card.Description>
      </Card.Header>
      <Card.Content>
        <form onsubmit={create} class="grid max-w-none gap-5" novalidate>
          {#if errors.form}<Notice variant="error" class="my-0">{errors.form}</Notice>{/if}
          <div class="grid items-start gap-5 sm:grid-cols-2">
            <Field label="Name" error={errors.label} required>
              {#snippet children(props)}
                <Input {...props} type="text" bind:value={() => label, rename} />
              {/snippet}
            </Field>
            <Field label="ID" description="Made from the name until you change it." error={errors.id} required>
              {#snippet children(props)}
                <Input {...props} type="text" class="font-mono" placeholder="footer" bind:value={id} />
              {/snippet}
            </Field>
          </div>
          <FormActions>
            <Button type="submit">Add menu</Button>
            <Button variant="ghost" onclick={() => (adding = false)}>Cancel</Button>
          </FormActions>
        </form>
      </Card.Content>
    </Card.Root>
  </section>
{/if}
