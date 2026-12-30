<script lang="ts">
  import { Link, page, useForm } from '@inertiajs/svelte';
  import { Button, buttonVariants } from '$lib/components/ui/button';
  import * as Card from '$lib/components/ui/card';
  import { Input } from '$lib/components/ui/input';
  import PasswordField from '$lib/PasswordField.svelte';
  import { Field, Notice, PageHeader } from '$lib/ui';

  interface Props {
    canRegister: boolean;
    notice: string | null;
    providers: { id: string; label: string }[];
  }
  let { canRegister, notice, providers }: Props = $props();

  const form = useForm({ name: '', password: '' });

  function submit(event: SubmitEvent) {
    event.preventDefault();
    // A wrong password goes to the name field: the message never says which of the two was wrong.
    form.post('/user/login', { onError: () => form.reset('password') });
  }
</script>

<div class="mx-auto grid w-full max-w-md gap-6 sm:py-6">
  <p class="font-display m-0 text-center text-xl font-bold tracking-tight">{page.props.site.name}</p>
  <Card.Root>
    <Card.Header>
      <PageHeader title="Log in" description="Welcome back. Log in to continue." class="mb-0" />
    </Card.Header>
    <Card.Content class="gap-6">
      {#if notice}<Notice class="my-0">{notice}</Notice>{/if}
      <form class="grid gap-5" onsubmit={submit}>
        <Field label="Name or email address" error={form.errors.name} required>
          {#snippet children(props)}
            <Input
              {...props}
              type="text"
              name="name"
              autocomplete="username"
              autocapitalize="off"
              spellcheck={false}
              bind:value={form.name}
            />
          {/snippet}
        </Field>
        <PasswordField
          label="Password"
          name="password"
          autocomplete="current-password"
          required
          error={form.errors.password}
          bind:value={form.password}
        />
        <Button type="submit" size="lg" class="w-full" disabled={form.processing}>Log in</Button>
      </form>
      {#if providers.length}
        <section aria-labelledby="sso-heading" class="grid gap-3">
          <div class="text-muted-foreground flex items-center gap-3 text-sm">
            <span class="bg-border h-px flex-1" aria-hidden="true"></span>
            <h2 id="sso-heading" class="m-0 text-sm font-medium">Or log in with</h2>
            <span class="bg-border h-px flex-1" aria-hidden="true"></span>
          </div>
          <ul class="m-0 grid list-none gap-2 p-0">
            {#each providers as provider (provider.id)}
              <li>
                <!-- A plain link: the provider's page is another website. -->
                <a href={`/user/sso/${provider.id}`} data-slot="button" class={buttonVariants({ variant: 'outline', size: 'lg', class: 'w-full' })}
                  ><span class="sr-only">Log in with </span>{provider.label}</a
                >
              </li>
            {/each}
          </ul>
        </section>
      {/if}
    </Card.Content>
    <Card.Footer class="text-muted-foreground flex-wrap justify-between gap-x-4 gap-y-2 border-t text-sm">
      <Link href="/user/password">Forgot your password?</Link>
      {#if canRegister}
        <span>New here? <Link href="/user/register">Create an account</Link></span>
      {/if}
    </Card.Footer>
  </Card.Root>
</div>
