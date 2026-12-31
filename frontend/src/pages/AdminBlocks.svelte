<script lang="ts">
  import { router } from '@inertiajs/svelte';
  import ChevronRight from '@lucide/svelte/icons/chevron-right';
  import Plus from '@lucide/svelte/icons/plus';
  import { tick, untrack } from 'svelte';
  import { SvelteMap } from 'svelte/reactivity';
  import { Badge } from '$lib/components/ui/badge';
  import { Button } from '$lib/components/ui/button';
  import * as Card from '$lib/components/ui/card';
  import { Checkbox } from '$lib/components/ui/checkbox';
  import * as Collapsible from '$lib/components/ui/collapsible';
  import { Input } from '$lib/components/ui/input';
  import { NativeSelect } from '$lib/components/ui/native-select';
  import { Textarea } from '$lib/components/ui/textarea';
  import { EmptyState, Field, Fieldset, FormActions, Notice, PageHeader } from '$lib/ui';
  import type { BlockOptions, Option, PlacedBlock, Region } from '../lib/blocks';
  import MoveButtons from '../lib/MoveButtons.svelte';
  import RichText from '../lib/RichText.svelte';
  import { announce } from '../lib/structure';
  import type { Errors, MediaItem } from '../lib/types';

  interface Props {
    placed: PlacedBlock[];
    options: BlockOptions;
    media: MediaItem[];
    errors: Errors;
  }
  let { placed, options, media, errors }: Props = $props();

  // Kept as it was when the form opened, so that the server can tell whether
  // someone else has changed it since.
  let original = untrack(() => $state.snapshot(placed));
  let blocks = $state(structuredClone(original));
  let newType = $state('text');

  const name = (from: Option[], id: string) => from.find((option) => option.id === id)?.name ?? id;

  let newRegion = $state<Region>('sidebar');

  const regions: { id: Region; name: string; description: string }[] = [
    { id: 'header', name: 'Header', description: 'At the top of every page, beside the site name.' },
    { id: 'sidebar', name: 'Sidebar', description: 'Beside the content, or under it on phones.' },
    { id: 'footer', name: 'Footer', description: 'At the bottom of every page.' },
  ];
  const regionName = (id: string) => regions.find((region) => region.id === id)?.name ?? id;

  /** A number for each block, to find its card again after it moves. */
  const numbers = new WeakMap<PlacedBlock, number>();
  let next = 0;
  function number(block: PlacedBlock) {
    if (!numbers.has(block)) numbers.set(block, next++);
    return numbers.get(block)!;
  }

  /** Which blocks are open. New blocks open, the others start closed. */
  const open = new SvelteMap<PlacedBlock, boolean>();
  const errorsOf = (index: number) => Object.keys(errors).some((key) => key.startsWith(`blocks.${index}.`));
  $effect(() => {
    blocks.forEach((block, index) => {
      if (errorsOf(index)) open.set(block, true);
    });
  });

  /** What a block shows, for its summary: its title, or else its menu or view. */
  function summary(block: PlacedBlock) {
    if (block.title.trim()) return block.title.trim();
    if (block.block_type === 'menu' && block.settings.menu) return name(options.menus, block.settings.menu);
    if (block.block_type === 'view' && block.settings.view) return name(options.views, block.settings.view);
    return 'No title';
  }

  const nameOf = (block: PlacedBlock) => {
    const shown = summary(block);
    return shown === 'No title' ? `${name(options.blockTypes, block.block_type)} block` : shown;
  };

  /** The blocks of a region, in order, with where they are in the whole list. */
  const inRegion = (region: Region) =>
    blocks.flatMap((block, index) => (block.region === region ? [{ block, index }] : []));

  /** Moves a block past the next one in its region. */
  function moveInRegion(index: number, by: -1 | 1) {
    const region = blocks[index].region;
    let other = index + by;
    while (other >= 0 && other < blocks.length && blocks[other].region !== region) other += by;
    if (other < 0 || other >= blocks.length) return;
    [blocks[index], blocks[other]] = [blocks[other], blocks[index]];
  }

  /** Puts focus on a block's summary, after it is drawn in its new place. */
  async function focusBlock(block: PlacedBlock, selector = '[data-slot=collapsible-trigger]') {
    await tick();
    document.querySelector<HTMLElement>(`[data-block="${number(block)}"] ${selector}`)?.focus();
  }

  async function changeRegion(block: PlacedBlock) {
    await focusBlock(block, 'select[data-region]');
    announce(`${nameOf(block)} moved to the ${regionName(block.region).toLowerCase()}.`);
  }

  function add() {
    const settings = { menu: { menu: null }, view: { view: null, limit: 5 }, text: { text: '' } };
    const block: PlacedBlock = {
      title: '',
      region: newRegion,
      block_type: newType,
      settings: settings[newType as keyof typeof settings] ?? {},
      show: { paths: [], content_types: [], roles: [] },
    };
    blocks.push(block);
    const added = blocks[blocks.length - 1];
    open.set(added, true);
    focusBlock(added, 'input');
  }

  function toggle(list: string[], id: string, on: boolean) {
    if (on) list.push(id);
    else list.splice(list.indexOf(id), 1);
  }

  const toPaths = (text: string) =>
    text
      .split('\n')
      .map((path) => path.trim())
      .filter(Boolean);

  function save(event: SubmitEvent) {
    event.preventDefault();
    router.post('/admin/blocks', { original, changed: $state.snapshot(blocks) } as any, {
      onSuccess: () => {
        original = $state.snapshot(placed);
        blocks = structuredClone(original);
      },
    });
  }
</script>

{#snippet choices(label: string, from: Option[], chosen: string[], error?: string)}
  <Fieldset legend={label} {error}>
    <div class="grid gap-2">
      {#each from as option (option.id)}
        <label class="flex min-h-6 items-center gap-2 text-sm">
          <Checkbox
            checked={chosen.includes(option.id)}
            onCheckedChange={(on) => toggle(chosen, option.id, on)}
          />
          {option.name}
        </label>
      {/each}
    </div>
  </Fieldset>
{/snippet}

{#snippet blockCard(block: PlacedBlock, index: number, position: number, count: number)}
  {const blockName = $derived(nameOf(block))}
  <li data-block={number(block)}>
    <Collapsible.Root
      bind:open={() => open.get(block) ?? false, (value) => open.set(block, value)}
      class="bg-background rounded-lg border"
    >
      <div class="flex flex-wrap items-center gap-x-2 gap-y-1 py-1.5 pr-2 pl-1.5">
        <h3 class="m-0 min-w-0 flex-1 basis-60 text-base font-normal">
          <Collapsible.Trigger
            class="hover:bg-muted group flex min-h-11 w-full min-w-0 flex-wrap items-center gap-x-3 gap-y-1 rounded-md px-2 py-1.5 text-left"
          >
            <ChevronRight
              class="text-muted-foreground size-4 shrink-0 transition-transform group-data-[state=open]:rotate-90"
              aria-hidden="true"
            />
            <span class="min-w-0 flex-1 basis-32 truncate font-medium">{summary(block)}</span>
            <span class="flex flex-wrap gap-1.5">
              <Badge variant="secondary">{name(options.blockTypes, block.block_type)}</Badge>
              {#if block.show.paths.length || block.show.content_types.length || block.show.roles.length}
                <Badge variant="outline">On some pages</Badge>
              {/if}
              {#if errorsOf(index)}<Badge variant="destructive">Needs a fix</Badge>{/if}
            </span>
          </Collapsible.Trigger>
        </h3>
        <span class="ml-auto flex items-center">
          <MoveButtons name={blockName} index={position} {count} onmove={(by) => moveInRegion(index, by)} />
          <Button variant="ghost" size="sm" class="text-destructive" onclick={() => blocks.splice(index, 1)}>
            Remove<span class="sr-only"> {blockName}</span>
          </Button>
        </span>
      </div>
      <Collapsible.Content>
        <div class="grid gap-5 border-t px-4 py-5">
          <div class="grid items-start gap-5 sm:grid-cols-2">
            <Field label="Title (optional)" description="Shown above the block.">
              {#snippet children(props)}
                <Input {...props} type="text" bind:value={block.title} />
              {/snippet}
            </Field>
            <Field label="Region">
              {#snippet children(props)}
                <NativeSelect
                  {...props}
                  class="w-full"
                  data-region
                  bind:value={block.region}
                  onchange={() => changeRegion(block)}
                >
                  {#each regions as region (region.id)}<option value={region.id}>{region.name}</option>{/each}
                </NativeSelect>
              {/snippet}
            </Field>
            {#if block.block_type === 'menu'}
              <Field label="Menu" error={errors[`blocks.${index}.settings`]}>
                {#snippet children(props)}
                  <NativeSelect {...props} class="w-full" bind:value={block.settings.menu}>
                    {#each options.menus as menu (menu.id)}<option value={menu.id}>{menu.name}</option>{/each}
                  </NativeSelect>
                {/snippet}
              </Field>
            {:else if block.block_type === 'view'}
              <Field label="View" error={errors[`blocks.${index}.settings`]}>
                {#snippet children(props)}
                  <NativeSelect {...props} class="w-full" bind:value={block.settings.view}>
                    {#each options.views as view (view.id)}<option value={view.id}>{view.name}</option>{/each}
                  </NativeSelect>
                {/snippet}
              </Field>
              <Field label="Number of results">
                {#snippet children(props)}
                  <Input {...props} type="number" min="1" max="20" class="sm:max-w-40" bind:value={block.settings.limit} />
                {/snippet}
              </Field>
            {/if}
          </div>
          {#if block.block_type === 'text'}
            <RichText label="Text" {media} bind:value={block.settings.text} />
          {/if}
          {#if block.block_type !== 'menu' && block.block_type !== 'view' && errors[`blocks.${index}.settings`]}
            <p class="text-destructive m-0 text-sm font-medium">{errors[`blocks.${index}.settings`]}</p>
          {/if}
          <section class="bg-muted/40 grid gap-4 rounded-lg border p-4" aria-labelledby="where-{number(block)}">
            <div>
              <h4 id="where-{number(block)}" class="m-0 text-sm font-semibold">Where it appears</h4>
              <p class="text-muted-foreground m-0 text-sm">Leave these empty to show it everywhere.</p>
            </div>
            <div class="grid items-start gap-5 md:grid-cols-3">
              <Field label="Paths, one per line" error={errors[`blocks.${index}.paths`]}>
                {#snippet children(props)}
                  <Textarea
                    {...props}
                    rows={3}
                    class="font-mono"
                    placeholder="/news/*"
                    value={block.show.paths.join('\n')}
                    onchange={(event) => (block.show.paths = toPaths(event.currentTarget.value))}
                  />
                {/snippet}
              </Field>
              {@render choices('Content types', options.contentTypes, block.show.content_types, errors[`blocks.${index}.content_types`])}
              {@render choices('Roles', options.roles, block.show.roles, errors[`blocks.${index}.roles`])}
            </div>
          </section>
        </div>
      </Collapsible.Content>
    </Collapsible.Root>
  </li>
{/snippet}

<PageHeader
  title="Blocks"
  description="Blocks appear around public pages, in this order within each region. Save to put the changes on the site."
/>

<form onsubmit={save} class="grid max-w-none gap-6" novalidate>
  {#if errors.form}<Notice variant="error" class="my-0">{errors.form}</Notice>{/if}

  {#each regions as region (region.id)}
    {const placed = $derived(inRegion(region.id))}
    <Card.Root>
      <Card.Header>
        <h2 class="m-0 flex items-center gap-2 text-lg font-semibold">
          {region.name}
          <Badge variant="outline">{placed.length === 1 ? '1 block' : `${placed.length} blocks`}</Badge>
        </h2>
        <Card.Description>{region.description}</Card.Description>
      </Card.Header>
      <Card.Content>
        {#if placed.length}
          <ol class="m-0 grid list-none gap-2 p-0" data-slot="blocks">
            {#each placed as { block, index }, position (block)}
              {@render blockCard(block, index, position, placed.length)}
            {/each}
          </ol>
        {:else}
          <EmptyState title={`No blocks in the ${region.name.toLowerCase()}`} class="py-6" />
        {/if}
      </Card.Content>
    </Card.Root>
  {/each}

  <Card.Root>
    <Card.Header>
      <h2 class="m-0 text-lg font-semibold">Add a block</h2>
      <Card.Description>It is added at the end of its region.</Card.Description>
    </Card.Header>
    <Card.Content>
      <div class="flex flex-wrap items-end gap-3">
        <Field label="Type of block" class="min-w-48">
          {#snippet children(props)}
            <NativeSelect {...props} class="w-full" bind:value={newType}>
              {#each options.blockTypes as type (type.id)}<option value={type.id}>{type.name}</option>{/each}
            </NativeSelect>
          {/snippet}
        </Field>
        <Field label="Region" class="min-w-40">
          {#snippet children(props)}
            <NativeSelect {...props} class="w-full" bind:value={newRegion}>
              {#each regions as region (region.id)}<option value={region.id}>{region.name}</option>{/each}
            </NativeSelect>
          {/snippet}
        </Field>
        <Button variant="outline" onclick={add}><Plus aria-hidden="true" />Add block</Button>
      </div>
    </Card.Content>
  </Card.Root>

  <FormActions class="border-t-0 pt-0">
    <Button type="submit">Save</Button>
  </FormActions>
</form>
