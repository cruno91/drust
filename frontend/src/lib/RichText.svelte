<script lang="ts">
  import type { Editor } from '@tiptap/core';
  import Bold from '@lucide/svelte/icons/bold';
  import Heading2 from '@lucide/svelte/icons/heading-2';
  import Heading3 from '@lucide/svelte/icons/heading-3';
  import ImagePlus from '@lucide/svelte/icons/image-plus';
  import Italic from '@lucide/svelte/icons/italic';
  import Link2 from '@lucide/svelte/icons/link-2';
  import List from '@lucide/svelte/icons/list';
  import ListOrdered from '@lucide/svelte/icons/list-ordered';
  import Quote from '@lucide/svelte/icons/quote';
  import { onMount, type Component } from 'svelte';
  import * as Tooltip from '$lib/components/ui/tooltip';
  import { cn } from '$lib/utils';
  import MediaDialog from './MediaDialog.svelte';
  import type { MediaItem } from './types';

  interface Props {
    label: string;
    value: string;
    /** Details of the images that are already in the text. */
    media: MediaItem[];
  }
  let { label, value = $bindable(), media }: Props = $props();

  let dialog: MediaDialog;
  const picked: MediaItem[] = [];
  const thumbnail = (id: number) =>
    [...picked, ...media].find((item) => item.id === id)?.thumbnail;

  function addImage(item: MediaItem) {
    picked.push(item);
    const image = { type: 'mediaImage', attrs: { id: item.id } };
    current?.editor.chain().focus().insertContent(image).run();
  }

  let element: HTMLElement;
  // Wrapped in a new object on every change, so that the buttons update.
  let current = $state.raw<{ editor: Editor }>();

  onMount(() => {
    let editor: Editor | undefined;
    let closed = false;
    // Loaded only where it is needed, because it is large.
    import('./editor').then(({ createEditor }) => {
      if (closed) return;
      editor = createEditor(
        {
          element,
          content: value,
          editorProps: {
            attributes: {
              role: 'textbox',
              'aria-multiline': 'true',
              'aria-label': label,
              class: 'prose min-h-48 max-w-none px-3 py-2',
            },
          },
          onTransaction: ({ editor }) => (current = { editor }),
          onUpdate: ({ editor }) => (value = editor.getHTML()),
        },
        thumbnail,
      );
      current = { editor };
    });
    return () => {
      closed = true;
      editor?.destroy();
    };
  });

  function setLink(editor: Editor) {
    const href = prompt('Link address', editor.getAttributes('link').href ?? 'https://');
    if (href === null) return;
    const chain = editor.chain().focus().extendMarkRange('link');
    (href ? chain.setLink({ href }) : chain.unsetLink()).run();
  }

  interface Tool {
    name: string;
    icon: Component<{ class?: string; 'aria-hidden'?: 'true' }>;
    /** The keys that do the same in the text, as `aria-keyshortcuts` writes them. */
    keys?: string;
    /** Whether it is on where the cursor is. Tools without it are actions, not toggles. */
    active?: (e: Editor) => boolean;
    run: (e: Editor) => unknown;
    /** Starts a new group of tools. */
    group?: boolean;
  }
  const tools: Tool[] = [
    {
      name: 'Bold',
      icon: Bold,
      keys: 'Mod+B',
      active: (e) => e.isActive('bold'),
      run: (e) => e.chain().focus().toggleBold().run(),
    },
    {
      name: 'Italic',
      icon: Italic,
      keys: 'Mod+I',
      active: (e) => e.isActive('italic'),
      run: (e) => e.chain().focus().toggleItalic().run(),
    },
    { name: 'Link', icon: Link2, active: (e) => e.isActive('link'), run: setLink },
    {
      name: 'Heading',
      icon: Heading2,
      keys: 'Mod+Alt+2',
      active: (e) => e.isActive('heading', { level: 2 }),
      run: (e) => e.chain().focus().toggleHeading({ level: 2 }).run(),
      group: true,
    },
    {
      name: 'Subheading',
      icon: Heading3,
      keys: 'Mod+Alt+3',
      active: (e) => e.isActive('heading', { level: 3 }),
      run: (e) => e.chain().focus().toggleHeading({ level: 3 }).run(),
    },
    {
      name: 'List',
      icon: List,
      keys: 'Mod+Shift+8',
      active: (e) => e.isActive('bulletList'),
      run: (e) => e.chain().focus().toggleBulletList().run(),
      group: true,
    },
    {
      name: 'Numbered list',
      icon: ListOrdered,
      keys: 'Mod+Shift+7',
      active: (e) => e.isActive('orderedList'),
      run: (e) => e.chain().focus().toggleOrderedList().run(),
    },
    {
      name: 'Quote',
      icon: Quote,
      keys: 'Mod+Shift+B',
      active: (e) => e.isActive('blockquote'),
      run: (e) => e.chain().focus().toggleBlockquote().run(),
    },
    { name: 'Image', icon: ImagePlus, run: () => dialog.open(), group: true },
  ];

  // The shortcuts are tiptap's: the Command key on a Mac, Control elsewhere.
  let mac = $state(false);
  onMount(() => {
    mac = /Mac|iPhone|iPad/.test(navigator.platform);
  });
  /** For `aria-keyshortcuts`. */
  const ariaKeys = (keys: string) => keys.replace('Mod', mac ? 'Meta' : 'Control');
  /** For the tooltip, the way this computer writes it. */
  const shownKeys = (keys: string) =>
    mac
      ? keys.replace('Mod+', '⌘').replace('Alt+', '⌥').replace('Shift+', '⇧')
      : keys.replace('Mod', 'Ctrl');

  // One button of the toolbar is in the tab order; the arrow keys move between them
  // (the toolbar pattern of WAI-ARIA), and Tab goes on to the text.
  let focusIndex = $state(0);

  function move(event: KeyboardEvent & { currentTarget: HTMLElement }) {
    const last = tools.length - 1;
    const next = {
      ArrowRight: focusIndex === last ? 0 : focusIndex + 1,
      ArrowLeft: focusIndex === 0 ? last : focusIndex - 1,
      Home: 0,
      End: last,
    }[event.key];
    if (next === undefined) return;
    event.preventDefault();
    focusIndex = next;
    event.currentTarget.querySelectorAll<HTMLElement>('[data-slot="toolbar-button"]')[next]?.focus();
  }
</script>

<div
  class="border-input bg-background focus-within:border-ring dark:bg-input/30 min-w-0 flex-1 rounded-md border shadow-xs [&_img.ProseMirror-selectednode]:outline-2 [&_img.ProseMirror-selectednode]:outline-ring"
>
  {#if current}
    {@const { editor } = current}
    <Tooltip.Provider delayDuration={400}>
      <div
        role="toolbar"
        tabindex="-1"
        aria-label={`${label} formatting`}
        class="bg-muted/60 flex flex-wrap items-center gap-0.5 rounded-t-md border-b p-1"
        onkeydown={move}
      >
        {#each tools as tool, index (tool.name)}
          {@const pressed = tool.active?.(editor) ?? false}
          {#if tool.group}<span class="bg-border mx-1 hidden h-5 w-px sm:block" aria-hidden="true"></span>{/if}
          <Tooltip.Root>
            <!-- Clicking a button keeps the cursor in the text. -->
            <Tooltip.Trigger
              type="button"
              data-slot="toolbar-button"
              tabindex={index === focusIndex ? 0 : -1}
              aria-label={tool.name}
              aria-pressed={tool.active ? pressed : undefined}
              aria-keyshortcuts={tool.keys && ariaKeys(tool.keys)}
              class={cn(
                'text-foreground hover:bg-background inline-flex size-8 items-center justify-center rounded-md border border-transparent',
                pressed && 'border-primary bg-background text-primary shadow-xs',
              )}
              onmousedown={(event: MouseEvent) => event.preventDefault()}
              onfocus={() => (focusIndex = index)}
              onclick={() => tool.run(editor)}
            >
              <tool.icon class="size-4" aria-hidden="true" />
            </Tooltip.Trigger>
            <Tooltip.Content>
              {tool.name}{#if tool.keys}<span class="opacity-80"> ({shownKeys(tool.keys)})</span>{/if}
            </Tooltip.Content>
          </Tooltip.Root>
        {/each}
      </div>
    </Tooltip.Provider>
  {/if}
  <div bind:this={element}></div>
</div>
<MediaDialog bind:this={dialog} imagesOnly onpick={addImage} />
