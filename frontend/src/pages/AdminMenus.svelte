<script lang="ts">
  import Title from '../lib/Title.svelte';
  import { Link, router } from '@inertiajs/svelte';
  import Field from '../lib/Field.svelte';
  import type { Menu } from '../lib/menus';
  import type { Errors } from '../lib/types';

  let { menus, errors }: { menus: Menu[]; errors: Errors } = $props();
  let id = $state('');
  let label = $state('');

  function create(event: SubmitEvent) {
    event.preventDefault();
    router.post('/admin/menus', { original: null, changed: { id, label, links: [] } });
  }
</script>

<Title text="Menus" />

<h1>Menus</h1>
<ul>
  {#each menus as menu (menu.id)}
    <li><Link href={`/admin/menus/${menu.id}`}>{menu.label}</Link></li>
  {/each}
</ul>

<h2>Add a menu</h2>
<form onsubmit={create}>
  <Field label="Name" error={errors.label}><input type="text" bind:value={label} /></Field>
  <Field label="ID" error={errors.id}>
    <input type="text" placeholder="footer" bind:value={id} />
  </Field>
  <button>Add menu</button>
</form>
