import type { FieldValue, FormField } from './types';

/** What a field starts with before anything is entered. */
export function emptyValue(field: FormField): FieldValue {
  switch (field.widget) {
    case 'NumberInput':
      return { type: 'int', value: null };
    case 'Checkbox':
      return { type: 'bool', value: false };
    case 'TermSelect':
    case 'MediaSelect':
      return { type: 'ref', value: null };
    case 'RichText':
      return { type: 'html', value: '' };
    default:
      return { type: 'text', value: '' };
  }
}
