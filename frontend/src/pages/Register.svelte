<script lang="ts">
  import { Link, page, useForm } from '@inertiajs/svelte';
  import { Button } from '$lib/components/ui/button';
  import * as Card from '$lib/components/ui/card';
  import { Input } from '$lib/components/ui/input';
  import { Field, Notice, PageHeader } from '$lib/ui';

  const form = useForm({ name: '', email: '' });
  // Set when something is wrong with the whole form, such as too many attempts.
  const problem = $derived((form.errors as Record<string, string>).form);

  function submit(event: SubmitEvent) {
    event.preventDefault();
    form.post('/user/register');
  }
</script>

<div class="mx-auto grid w-full max-w-md gap-6 sm:py-6">
  <p class="font-display m-0 text-center text-xl font-bold tracking-tight">{page.props.site.name}</p>
  <Card.Root>
    <Card.Header>
      <PageHeader
        title="Create an account"
        description="We send a link to your email address. You choose your password after you open it."
        class="mb-0"
      />
    </Card.Header>
    <Card.Content class="gap-6">
      {#if problem}<Notice variant="error" class="my-0">{problem}</Notice>{/if}
      <form class="grid gap-5" onsubmit={submit}>
        <Field label="Name" description="Others see this name on what you write." error={form.errors.name} required>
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
        <Field label="Email address" error={form.errors.email} required>
          {#snippet children(props)}
            <Input {...props} type="email" name="email" autocomplete="email" bind:value={form.email} />
          {/snippet}
        </Field>
        <Button type="submit" size="lg" class="w-full" disabled={form.processing}>Create account</Button>
      </form>
    </Card.Content>
    <Card.Footer class="text-muted-foreground border-t text-sm">
      <p class="m-0">Already have an account? <Link href="/user/login">Log in</Link></p>
    </Card.Footer>
  </Card.Root>
</div>
