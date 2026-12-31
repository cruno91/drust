<script lang="ts">
  import { Link, page, useForm } from '@inertiajs/svelte';
  import { Button } from '$lib/components/ui/button';
  import * as Card from '$lib/components/ui/card';
  import { Input } from '$lib/components/ui/input';
  import { Field, Notice, PageHeader } from '$lib/ui';

  let { sent, message }: { sent: boolean; message?: string } = $props();

  const form = useForm({ email: '' });

  function submit(event: SubmitEvent) {
    event.preventDefault();
    form.post('/user/password');
  }
</script>

<div class="mx-auto grid w-full max-w-md gap-6 sm:py-6">
  <p class="font-display m-0 text-center text-xl font-bold tracking-tight">{page.props.site.name}</p>
  <Card.Root>
    <Card.Header>
      <PageHeader
        title="Forgot your password?"
        description={sent
          ? undefined
          : 'Enter the email address of your account. We will send you a link to choose a new password.'}
        class="mb-0"
      />
    </Card.Header>
    <Card.Content>
      {#if sent}
        <!-- The same message whether or not the address has an account. -->
        <Notice variant="success" class="my-0">{message}</Notice>
      {:else}
        <form class="grid gap-5" onsubmit={submit}>
          <Field label="Email address" error={form.errors.email} required>
            {#snippet children(props)}
              <Input {...props} type="email" name="email" autocomplete="email" bind:value={form.email} />
            {/snippet}
          </Field>
          <Button type="submit" size="lg" class="w-full" disabled={form.processing}>Send link</Button>
        </form>
      {/if}
    </Card.Content>
    <Card.Footer class="text-muted-foreground border-t text-sm">
      <p class="m-0">Remembered it? <Link href="/user/login">Back to log in</Link></p>
    </Card.Footer>
  </Card.Root>
</div>
