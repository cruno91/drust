<script lang="ts">
  import { Link, page, useForm } from '@inertiajs/svelte';
  import { Button } from '$lib/components/ui/button';
  import * as Card from '$lib/components/ui/card';
  import { Input } from '$lib/components/ui/input';
  import { Field, PageHeader } from '$lib/ui';

  const form = useForm({ code: '' });
  // Recovery codes have letters in them, so they need the whole keyboard.
  let recovery = $state(false);
  let input = $state<HTMLInputElement | null>(null);

  function submit(event: SubmitEvent) {
    event.preventDefault();
    form.post('/user/login/code', { onError: () => form.reset('code') });
  }

  function switchKind() {
    recovery = !recovery;
    form.code = '';
    form.clearErrors();
    input?.focus();
  }
</script>

<div class="mx-auto grid w-full max-w-md gap-6 sm:py-6">
  <p class="font-display m-0 text-center text-xl font-bold tracking-tight">{page.props.site.name}</p>
  <Card.Root>
    <Card.Header>
      <PageHeader
        title="Enter your code"
        description="Your account has two-factor login, so it takes one more step."
        class="mb-0"
      />
    </Card.Header>
    <Card.Content>
      <form class="grid gap-5" onsubmit={submit}>
        {#if recovery}
          <Field
            label="Recovery code"
            description="One of the codes you saved when you set up two-factor login. Each one works once."
            error={form.errors.code}
            required
          >
            {#snippet children(props)}
              <Input
                {...props}
                bind:ref={input}
                type="text"
                name="code"
                inputmode="text"
                autocomplete="off"
                autocapitalize="off"
                spellcheck={false}
                class="font-mono"
                bind:value={form.code}
              />
            {/snippet}
          </Field>
        {:else}
          <Field
            label="Code"
            description="The 6-digit code that your authenticator app shows now."
            error={form.errors.code}
            required
          >
            {#snippet children(props)}
              <Input
                {...props}
                bind:ref={input}
                type="text"
                name="code"
                inputmode="numeric"
                autocomplete="one-time-code"
                class="h-11 font-mono text-lg tracking-[0.3em]"
                bind:value={form.code}
              />
            {/snippet}
          </Field>
        {/if}
        <Button type="submit" size="lg" class="w-full" disabled={form.processing}>Log in</Button>
      </form>
    </Card.Content>
    <Card.Footer class="text-muted-foreground flex-wrap justify-between gap-x-4 gap-y-2 border-t text-sm">
      <Button variant="link" class="h-auto min-h-6 px-0" onclick={switchKind}>
        {recovery ? 'Use the code from your app' : 'Use a recovery code instead'}
      </Button>
      <Link href="/user/login">Start again</Link>
    </Card.Footer>
  </Card.Root>
</div>
