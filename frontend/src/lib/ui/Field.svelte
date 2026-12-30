<script lang="ts" module>
  /** What `Field` gives its control, so that the label, help and error belong to it. */
  export interface ControlProps {
    id: string;
    'aria-describedby'?: string;
    'aria-invalid'?: 'true';
    required?: boolean;
  }
</script>

<script lang="ts">
  import type { Snippet } from 'svelte';
  import type { Attachment } from 'svelte/attachments';
  import { cn } from '$lib/utils';

  interface Props {
    label: string;
    /** Help under the label, which stays visible while typing. */
    description?: string;
    error?: string;
    /** Marks the field as needed, in the label and on the control. */
    required?: boolean;
    class?: string;
    /** The control. Spread the props it gets onto the input: `{#snippet children(props)}`. */
    children: Snippet<[ControlProps]>;
  }
  let { label, description, error, required = false, class: className, children }: Props = $props();

  const id = $props.id();
  const describedBy = $derived(
    [description && `${id}-help`, error && `${id}-error`].filter(Boolean).join(' ') || undefined,
  );
  const control = $derived<ControlProps>({
    id,
    'aria-describedby': describedBy,
    'aria-invalid': error ? 'true' : undefined,
    required: required || undefined,
  });

  // Pages written before this component put a bare <input> inside, which does
  // not take the props above. Give it the help and the error here instead.
  const linkBareControl: Attachment<HTMLElement> = (label) => {
    const element = label.querySelector<HTMLElement>('input, select, textarea, [role="textbox"]');
    if (!element || element.id === id) return;
    if (describedBy) element.setAttribute('aria-describedby', describedBy);
    else element.removeAttribute('aria-describedby');
    if (error) element.setAttribute('aria-invalid', 'true');
    else element.removeAttribute('aria-invalid');
  };
</script>

<div class={cn('field grid gap-1.5', className)} data-invalid={error ? true : undefined}>
  <!-- The label holds the control, so that it names it even when the control
       has no id. It holds nothing else: whatever is inside a label becomes part
       of the control's name. -->
  <label class="grid gap-1.5" {@attach linkBareControl}>
    <span class="text-sm font-medium">
      {label}{#if required}<span class="text-destructive" aria-hidden="true"> *</span>{/if}
    </span>
    {@render children(control)}
  </label>
  {#if description}
    <!-- Read with the control, through aria-describedby. -->
    <p id="{id}-help" class="text-muted-foreground m-0 text-sm">{description}</p>
  {/if}
  {#if error}
    <p id="{id}-error" class="text-destructive m-0 text-sm font-medium">{error}</p>
  {/if}
</div>
