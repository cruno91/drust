import type { ContentType, FieldValue } from './types';

export type Filter =
  | { test: 'tagged'; term: number }
  | { test: 'title_contains'; text: string }
  | { test: 'contains'; field: string; text: string }
  | { test: 'equals'; field: string; value: FieldValue }
  | { test: 'at_least' | 'at_most'; field: string; value: number };

export interface View {
  id: string;
  label: string;
  path: string;
  permission: string | null;
  content_type: string | null;
  filters: Filter[];
  sort: { by: 'created' | 'title' | { field: string }; descending: boolean };
  page_size: number;
}

type Input = string | number | boolean | null;

/** A filter as it is being edited. */
export interface FilterRow {
  kind: string;
  value: Input;
}

/** Something content can be filtered by. */
export interface FilterKind {
  id: string;
  label: string;
  input: 'term' | 'text' | 'number' | 'yes_no';
  make: (value: any) => Filter;
}

/** The filters that work for a content type. */
export function filterKinds(type?: ContentType): FilterKind[] {
  const kinds: FilterKind[] = [
    { id: 'tagged', label: 'Has term', input: 'term', make: (term) => ({ test: 'tagged', term }) },
    {
      id: 'title_contains',
      label: 'Title contains',
      input: 'text',
      make: (text) => ({ test: 'title_contains', text }),
    },
  ];
  for (const { name: field, label, field_type } of type?.fields ?? []) {
    const add = (
      test: 'contains' | 'equals' | 'at_least' | 'at_most',
      words: string,
      input: FilterKind['input'],
      make: FilterKind['make'],
    ) => kinds.push({ id: `${test}:${field}`, label: `${label} ${words}`, input, make });

    if (field_type === 'text' || field_type === 'long_text') {
      add('contains', 'contains', 'text', (text) => ({ test: 'contains', field, text }));
    }
    if (field_type === 'text') {
      const make = (value: string): Filter => ({
        test: 'equals',
        field,
        value: { type: 'text', value },
      });
      add('equals', 'is', 'text', make);
    }
    if (field_type === 'integer') {
      const make = (value: number): Filter => ({
        test: 'equals',
        field,
        value: { type: 'int', value },
      });
      add('equals', 'is', 'number', make);
      add('at_least', 'is at least', 'number', (value) => ({ test: 'at_least', field, value }));
      add('at_most', 'is at most', 'number', (value) => ({ test: 'at_most', field, value }));
    }
    if (field_type === 'boolean') {
      const make = (value: boolean): Filter => ({
        test: 'equals',
        field,
        value: { type: 'bool', value },
      });
      add('equals', 'is', 'yes_no', make);
    }
  }
  return kinds;
}

/** Turns a saved filter back into something to edit. */
export function toRow(filter: Filter): FilterRow {
  switch (filter.test) {
    case 'tagged':
      return { kind: 'tagged', value: filter.term };
    case 'title_contains':
      return { kind: 'title_contains', value: filter.text };
    case 'contains':
      return { kind: `contains:${filter.field}`, value: filter.text };
    case 'equals':
      return { kind: `equals:${filter.field}`, value: filter.value.value };
    default:
      return { kind: `${filter.test}:${filter.field}`, value: filter.value };
  }
}

export const isComplete = ({ value }: FilterRow) =>
  value !== null && value !== undefined && value !== '';
