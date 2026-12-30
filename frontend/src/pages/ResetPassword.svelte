<script lang="ts">
  import { page, useForm } from '@inertiajs/svelte';
  import { Button } from '$lib/components/ui/button';
  import * as Card from '$lib/components/ui/card';
  import PasswordField from '$lib/PasswordField.svelte';
  import { PageHeader } from '$lib/ui';

  let { name, signingUp }: { name: string; signingUp: boolean } = $props();

  const form = useForm({ password: '' });

  function submit(event: SubmitEvent) {
    event.preventDefault();
    // The link is part of this page's address.
    form.post(window.location.pathname, { onError: () => form.reset('password') });
  }
</script>

<div class="mx-auto grid w-full max-w-md gap-6 sm:py-6">
  <p class="font-display m-0 text-center text-xl font-bold tracking-tight">{page.props.site.name}</p>
  <Card.Root>
    <Card.Header>
      <PageHeader
        title={signingUp ? 'Choose your password' : 'Choose a new password'}
        description={signingUp
          ? `This is for the account ${name}.`
          : 'This logs you out everywhere and deletes your access tokens. You can make new tokens afterwards.'}
        class="mb-0"
      />
    </Card.Header>
    <Card.Content>
      <form class="grid gap-5" onsubmit={submit}>
        <PasswordField
          label="New password"
          name="password"
          autocomplete="new-password"
          description="At least 8 characters. A few words that only you would put together make a strong one."
          required
          error={form.errors.password}
          bind:value={form.password}
        />
        <Button type="submit" size="lg" class="w-full" disabled={form.processing}
          >{signingUp ? 'Save password' : 'Change password'}</Button
        >
      </form>
    </Card.Content>
  </Card.Root>
</div>
