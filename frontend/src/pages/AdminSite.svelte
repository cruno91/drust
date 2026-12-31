<script lang="ts">
  import { router } from '@inertiajs/svelte';
  import { untrack } from 'svelte';
  import { Button } from '$lib/components/ui/button';
  import * as Card from '$lib/components/ui/card';
  import { Checkbox } from '$lib/components/ui/checkbox';
  import { Input } from '$lib/components/ui/input';
  import { NativeSelect, NativeSelectOption } from '$lib/components/ui/native-select';
  import { Field, FormActions, Notice, PageHeader } from '$lib/ui';
  import type { LinkOptions, LinkTarget } from '../lib/menus';
  import TargetInput from '../lib/TargetInput.svelte';
  import { themes } from '../themes';
  import type { Errors } from '../lib/types';

  interface Settings {
    name: string;
    front_page: LinkTarget | null;
    theme: string;
    admin_theme: string;
    search_language: string;
  }
  let { settings, options, errors }: { settings: Settings; options: LinkOptions; errors: Errors } =
    $props();

  // Kept as it was when the form opened, so that the server can tell whether
  // someone else has changed it since.
  let original = untrack(() => $state.snapshot(settings));
  let form = $state(structuredClone(original));
  let saved = $state(false);
  let missing = $state(false);

  const languages = [
    ['simple', 'No language: words are matched exactly'],
    ['danish', 'Danish'],
    ['dutch', 'Dutch'],
    ['english', 'English'],
    ['finnish', 'Finnish'],
    ['french', 'French'],
    ['german', 'German'],
    ['italian', 'Italian'],
    ['norwegian', 'Norwegian'],
    ['portuguese', 'Portuguese'],
    ['russian', 'Russian'],
    ['spanish', 'Spanish'],
    ['swedish', 'Swedish'],
  ];

  // A stored theme that is no longer in the frontend still shows as chosen.
  function themeChoices(current: string) {
    if (themes.some(({ id }) => id === current)) return themes;
    return [...themes, { id: current, label: `Unknown theme (${current}), using the default look` }];
  }

  function save(event: SubmitEvent) {
    event.preventDefault();
    saved = false;
    missing = !!form.front_page && !form.front_page.value;
    if (missing) return;
    router.post('/admin/site', { original, changed: $state.snapshot(form) } as any, {
      onSuccess: () => {
        original = $state.snapshot(form);
        saved = true;
      },
    });
  }
</script>

<PageHeader title="Settings" description="The site's name, its front page, how it looks and how it searches." />

<form onsubmit={save} class="grid max-w-3xl gap-6">
  {#if errors.form}<Notice variant="error">{errors.form}</Notice>{/if}

  <Card.Root>
    <Card.Header>
      <Card.Title><h2 class="m-0 text-base font-semibold">Site</h2></Card.Title>
    </Card.Header>
    <Card.Content class="grid gap-5">
      <Field label="Site name" error={errors.name}>
        {#snippet children(props)}
          <Input {...props} type="text" autocomplete="organization" bind:value={form.name} />
        {/snippet}
      </Field>
      <label class="flex items-start gap-3 text-sm">
        <Checkbox
          class="mt-0.5"
          checked={!!form.front_page}
          onCheckedChange={(on) => (form.front_page = on ? { kind: 'node', value: null } : null)}
        />
        Choose what the front page shows, instead of the latest content
      </label>
      {#if form.front_page}
        <TargetInput
          {options}
          kinds={['node', 'view']}
          bind:target={form.front_page}
          error={missing ? 'Choose what to show.' : errors.front_page}
        />
      {/if}
    </Card.Content>
  </Card.Root>

  <Card.Root>
    <Card.Header>
      <Card.Title><h2 class="m-0 text-base font-semibold">Look</h2></Card.Title>
      <Card.Description>Visitors see one theme; administration pages can have another.</Card.Description>
    </Card.Header>
    <Card.Content class="grid items-start gap-5 sm:grid-cols-2">
      <Field label="Theme for the site" error={errors.theme}>
        {#snippet children(props)}
          <NativeSelect {...props} bind:value={form.theme} class="w-full">
            {#each themeChoices(form.theme) as { id, label } (id)}
              <NativeSelectOption value={id}>{label}</NativeSelectOption>
            {/each}
          </NativeSelect>
        {/snippet}
      </Field>
      <Field label="Theme for administration pages" error={errors.admin_theme}>
        {#snippet children(props)}
          <NativeSelect {...props} bind:value={form.admin_theme} class="w-full">
            {#each themeChoices(form.admin_theme) as { id, label } (id)}
              <NativeSelectOption value={id}>{label}</NativeSelectOption>
            {/each}
          </NativeSelect>
        {/snippet}
      </Field>
    </Card.Content>
  </Card.Root>

  <Card.Root>
    <Card.Header>
      <Card.Title><h2 class="m-0 text-base font-semibold">Search</h2></Card.Title>
    </Card.Header>
    <Card.Content>
      <Field
        label="Language of search"
        description="Decides which words count as the same, such as “run” and “running”. Changing it makes the site search its content again in the background."
        error={errors.search_language}
      >
        {#snippet children(props)}
          <NativeSelect {...props} bind:value={form.search_language} class="w-full sm:w-80">
            {#each languages as [id, label] (id)}<NativeSelectOption value={id}>{label}</NativeSelectOption>{/each}
          </NativeSelect>
        {/snippet}
      </Field>
    </Card.Content>
  </Card.Root>

  <FormActions>
    <Button type="submit">Save settings</Button>
    <span role="status" class="text-muted-foreground text-sm">{saved ? 'Saved' : ''}</span>
  </FormActions>
</form>
