<script lang="ts">
  import { router } from '@inertiajs/svelte';
  import Plus from '@lucide/svelte/icons/plus';
  import { untrack } from 'svelte';
  import { Button } from '$lib/components/ui/button';
  import * as Card from '$lib/components/ui/card';
  import { Checkbox } from '$lib/components/ui/checkbox';
  import { Fieldset, FormActions, Notice, PageHeader } from '$lib/ui';
  import FieldEditor, { blankField, editable, toDefinitions } from '../lib/FieldEditor.svelte';
  import type { Errors, FieldDefinition, Role } from '../lib/types';

  interface Settings {
    registration: 'admins_only' | 'visitors' | 'visitors_with_approval';
    two_factor_roles?: string[];
    fields: FieldDefinition[];
  }
  interface Props {
    settings: Settings;
    roles: Role[];
    secretKeySet: boolean;
    fieldTypes: { id: string; label: string }[];
    /** The content types that content references may be limited to. */
    contentTypes: { id: string; label: string }[];
    /** How many people have filled in each saved field. */
    answers: Record<string, number>;
    errors: Errors;
  }
  let { settings, roles, secretKeySet, fieldTypes, contentTypes, answers, errors }: Props = $props();

  // Kept as it was when the form opened, so that the server can tell whether
  // someone else has changed it since.
  const original = untrack(() => $state.snapshot(settings));
  let form = $state(
    untrack(() => ({
      registration: settings.registration,
      two_factor_roles: settings.two_factor_roles ?? [],
      fields: editable(settings.fields),
    })),
  );

  const modes = [
    ['admins_only', 'Only administrators add people', 'Nobody can register on the site.'],
    [
      'visitors',
      'Visitors can register, after confirming their email address',
      'They can log in once they open the link that is emailed to them.',
    ],
    [
      'visitors_with_approval',
      'Visitors can register, and an administrator approves them',
      'After confirming their email address, they wait on the People page until someone approves them.',
    ],
  ] as const;

  // Removing a field deletes what people entered in it, which has to be confirmed.
  const removed = $derived(
    original.fields.filter(
      (field) => answers[field.name] && !form.fields.some((other) => other.name === field.name),
    ),
  );
  let confirmed = $state(false);

  function setTwoFactor(role: string, on: boolean) {
    const others = form.two_factor_roles.filter((id) => id !== role);
    form.two_factor_roles = on ? [...others, role] : others;
  }

  function addField() {
    form.fields.push(blankField());
  }

  function save(event: SubmitEvent) {
    event.preventDefault();
    const changed = $state.snapshot(form);
    router.post('/admin/people/settings', {
      original,
      remove: removed.map((field) => field.name),
      changed: { ...changed, fields: toDefinitions(changed.fields) },
    } as any);
  }
</script>

<PageHeader
  title="Account settings"
  breadcrumbs={[{ label: 'People', href: '/admin/people' }]}
  description="Who can create an account, who must use two-factor login, and what people can say about themselves."
/>

<form onsubmit={save} class="grid max-w-3xl gap-6">
  {#if errors.form}<Notice variant="error" class="my-0">{errors.form}</Notice>{/if}

  <Card.Root>
    <Card.Header>
      <Card.Title><h2 class="m-0 text-base font-semibold">Registration</h2></Card.Title>
    </Card.Header>
    <Card.Content>
      <Fieldset legend="Who can create an account">
        <!-- Native radios: they belong to the form by name. -->
        {#each modes as [value, label, help] (value)}
          <label class="hover:bg-muted/50 has-checked:border-primary flex items-start gap-3 rounded-lg border p-3 text-sm">
            <input type="radio" name="registration" {value} bind:group={form.registration} class="mt-0.5 shrink-0" />
            <span class="grid gap-0.5">
              <span class="font-medium">{label}</span>
              <span class="text-muted-foreground">{help}</span>
            </span>
          </label>
        {/each}
      </Fieldset>
    </Card.Content>
  </Card.Root>

  <Card.Root>
    <Card.Header>
      <Card.Title><h2 class="m-0 text-base font-semibold">Two-factor login</h2></Card.Title>
    </Card.Header>
    <Card.Content class="grid gap-4">
      {#if !secretKeySet}
        <Notice variant="warning" class="my-0">Set SECRET_KEY on the server to turn this on.</Notice>
      {/if}
      <Fieldset
        legend="Roles that must use two-factor login"
        description={secretKeySet
          ? 'People with these roles are asked to set up an authenticator app, and cannot do anything else until they have.'
          : undefined}
        error={errors.two_factor_roles}
      >
        <div class="grid gap-3 sm:grid-cols-2">
          {#each roles.filter((role) => role.id !== 'anonymous') as role (role.id)}
            <label class="flex items-center gap-3 text-sm">
              <Checkbox
                checked={form.two_factor_roles.includes(role.id)}
                disabled={!secretKeySet && !form.two_factor_roles.includes(role.id)}
                onCheckedChange={(on) => setTwoFactor(role.id, on)}
              />
              {role.label}
            </label>
          {/each}
        </div>
      </Fieldset>
    </Card.Content>
  </Card.Root>

  <Card.Root>
    <Card.Header>
      <Card.Title><h2 class="m-0 text-base font-semibold">Profile fields</h2></Card.Title>
      <Card.Description>What people can say about themselves on their account page.</Card.Description>
    </Card.Header>
    <Card.Content class="grid gap-4">
      {#if form.fields.length === 0}
        <p class="text-muted-foreground m-0 text-sm">There are no profile fields yet.</p>
      {/if}
      <FieldEditor bind:fields={form.fields} {fieldTypes} {contentTypes} {errors} />
      <div>
        <Button variant="outline" onclick={addField}><Plus aria-hidden="true" />Add field</Button>
      </div>
    </Card.Content>
  </Card.Root>

  {#if removed.length}
    <Notice variant="warning" class="my-0" title="Removing fields deletes what people filled in.">
      <ul class="m-0 pl-5">
        {#each removed as field (field.name)}
          <li>
            {answers[field.name] === 1 ? '1 person has' : `${answers[field.name]} people have`} filled in
            {field.label}. Their answers will be deleted.
          </li>
        {/each}
      </ul>
      <label class="mt-2 flex items-center gap-3 font-medium">
        <Checkbox bind:checked={confirmed} />
        Delete their answers
      </label>
    </Notice>
  {/if}

  <FormActions>
    <Button type="submit" disabled={removed.length > 0 && !confirmed}>Save</Button>
  </FormActions>
</form>
