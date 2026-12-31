<script lang="ts">
  import type { Snippet } from 'svelte';
  import * as AlertDialog from '$lib/components/ui/alert-dialog';
  import { Button, type ButtonVariant } from '$lib/components/ui/button';

  /**
   * Asks before doing something that cannot be undone. Focus goes into the
   * dialog, stays there, and comes back to the button that opened it.
   */
  interface Props {
    /** What the button that opens the dialog says. */
    triggerLabel?: string;
    triggerVariant?: ButtonVariant;
    /** A button of the page's own instead. Spread the props onto it. */
    trigger?: Snippet<[Record<string, unknown>]>;
    title: string;
    description?: string;
    confirmLabel: string;
    cancelLabel?: string;
    /** Whether confirming destroys something, which colours the button. */
    destructive?: boolean;
    disabled?: boolean;
    onconfirm: () => void;
    children?: Snippet;
  }
  let {
    triggerLabel,
    triggerVariant,
    trigger,
    title,
    description,
    confirmLabel,
    cancelLabel = 'Cancel',
    destructive = false,
    disabled = false,
    onconfirm,
    children,
  }: Props = $props();
  let open = $state(false);
</script>

<AlertDialog.Root bind:open>
  <AlertDialog.Trigger {disabled}>
    {#snippet child({ props })}
      {#if trigger}
        {@render trigger(props)}
      {:else}
        <Button {...props} variant={triggerVariant ?? (destructive ? 'destructive' : 'outline')}>
          {triggerLabel ?? confirmLabel}
        </Button>
      {/if}
    {/snippet}
  </AlertDialog.Trigger>
  <AlertDialog.Content>
    <AlertDialog.Header>
      <AlertDialog.Title>{title}</AlertDialog.Title>
      {#if description}<AlertDialog.Description>{description}</AlertDialog.Description>{/if}
    </AlertDialog.Header>
    {@render children?.()}
    <AlertDialog.Footer>
      <AlertDialog.Cancel>{cancelLabel}</AlertDialog.Cancel>
      <AlertDialog.Action
        variant={destructive ? 'destructive-solid' : 'default'}
        onclick={() => {
          open = false;
          onconfirm();
        }}>{confirmLabel}</AlertDialog.Action
      >
    </AlertDialog.Footer>
  </AlertDialog.Content>
</AlertDialog.Root>
