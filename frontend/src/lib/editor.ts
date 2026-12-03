import { Editor, type EditorOptions } from '@tiptap/core';
import StarterKit from '@tiptap/starter-kit';

/** Offers the formatting that the server keeps. */
export function createEditor(options: Partial<EditorOptions>) {
  return new Editor({
    ...options,
    extensions: [
      StarterKit.configure({ heading: { levels: [2, 3, 4] }, link: { openOnClick: false } }),
    ],
  });
}
