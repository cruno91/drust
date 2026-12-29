import type { FieldValue, FormField } from './types';

/** What a field starts with before anything is entered. */
export function emptyValue(field: FormField): FieldValue {
  switch (field.widget) {
    case 'NumberInput':
      return { type: 'int', value: null };
    case 'DecimalInput':
      return { type: 'float', value: null };
    case 'DateInput':
      return { type: 'date', value: '' };
    case 'DateTimeInput':
      return { type: 'date_time', value: '' };
    case 'LinkInput':
      return { type: 'link', value: { url: '', title: '' } };
    case 'MetaInput':
      return { type: 'meta', value: { title: '', description: '', noindex: false } };
    case 'Checkbox':
      return { type: 'bool', value: false };
    case 'TermSelect':
    case 'MediaSelect':
    case 'ContentSelect':
      return { type: 'ref', value: null };
    case 'RichText':
      return { type: 'html', value: '' };
    default:
      return { type: 'text', value: '' };
  }
}
