<script lang="ts">
  import Eye from '@lucide/svelte/icons/eye';
  import EyeOff from '@lucide/svelte/icons/eye-off';
  import type { HTMLInputAttributes } from 'svelte/elements';
  import type { Attachment } from 'svelte/attachments';
  import { Input } from '$lib/components/ui/input';
  import { Field } from '$lib/ui';
  import { cn } from '$lib/utils';

  /**
   * A password field with a "Show password" button at the end of the input
   * (WCAG 3.3.8). The button sits after the input, outside its label, so Tab
   * reaches it after the input and it adds nothing to the field's name.
   * Pasting always works.
   */
  interface Props extends Omit<HTMLInputAttributes, 'type' | 'value' | 'class' | 'autocomplete' | 'files'> {
    label: string;
    description?: string;
    error?: string;
    required?: boolean;
    /** `current-password` to log in or confirm, `new-password` to choose one. */
    autocomplete: 'current-password' | 'new-password';
    value: string;
    class?: string;
  }
  let {
    label,
    description,
    error,
    required = false,
    autocomplete,
    value = $bindable(),
    class: className,
    ...rest
  }: Props = $props();

  let shown = $state(false);
  let input = $state<HTMLInputElement | null>(null);

  function toggle(event: MouseEvent) {
    const button = event.currentTarget as HTMLButtonElement;
    // Changing the type can lose the caret, so put it back where it was.
    const start = input?.selectionStart ?? null;
    const end = input?.selectionEnd ?? null;
    shown = !shown;
    queueMicrotask(() => {
      if (input && start !== null && end !== null) input.setSelectionRange(start, end);
      // Some browsers focus the input when its selection is set: focus stays on the button.
      if (document.activeElement !== button) button.focus();
    });
  }

  // The button is drawn over the input's right end. A long label can wrap, so
  // it follows wherever the input ends up.
  const alignWithInput: Attachment<HTMLElement> = (button) => {
    if (!input || typeof ResizeObserver === 'undefined') return;
    const field = input;
    const place = () => {
      button.style.top = `${field.offsetTop + (field.offsetHeight - button.offsetHeight) / 2}px`;
    };
    place();
    const observer = new ResizeObserver(place);
    observer.observe(field);
    observer.observe(button.parentElement ?? field);
    return () => observer.disconnect();
  };
</script>

<div class={cn('relative', className)}>
  <Field {label} {description} {error} {required}>
    {#snippet children(props)}
      <Input
        {...props}
        {...rest}
        bind:ref={input}
        type={shown ? 'text' : 'password'}
        {autocomplete}
        autocapitalize="off"
        spellcheck={false}
        bind:value
        class="pr-34"
      />
    {/snippet}
  </Field>
  <!-- Its own text names it, not aria-label, so the field's label stays the
       only thing called "password". -->
  <button
    type="button"
    aria-controls={input?.id}
    aria-pressed={shown}
    data-slot="password-toggle"
    class="text-muted-foreground hover:bg-muted hover:text-foreground focus-visible:ring-ring aria-pressed:text-foreground absolute top-[1.875rem] right-1 inline-flex h-7 items-center gap-1.5 rounded-sm px-2 text-xs font-medium outline-none focus-visible:ring-2"
    onclick={toggle}
    {@attach alignWithInput}
  >
    {#if shown}<EyeOff class="size-4" aria-hidden="true" />{:else}<Eye class="size-4" aria-hidden="true" />{/if}
    Show password
  </button>
</div>
