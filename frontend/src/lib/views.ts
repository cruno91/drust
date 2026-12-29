import { inputToMoment, momentToInput } from './date';
import type { ContentType, FieldValue, ListOption } from './types';

export type Filter =
  | { test: 'tagged'; term: number }
  | { test: 'title_contains'; text: string }
  | { test: 'keywords'; text: string }
  | { test: 'contains'; field: string; text: string }
  | { test: 'equals'; field: string; value: FieldValue }
  | { test: 'at_least' | 'at_most'; field: string; value: number | string };

export interface View {
  id: string;
  label: string;
  path: string;
  permission: string | null;
  content_type: string | null;
  filters: Filter[];
  sort: { by: 'created' | 'title' | 'relevance' | { field: string }; descending: boolean };
  page_size: number;
  display?: Display;
  group_by?: Column | null;
  exposed?: ExposedFilter[];
}

/** A filter that visitors choose. Its values are in the address, under `key`. */
export interface ExposedFilter {
  key: string;
  label: string;
  kind:
    | { type: 'keywords' }
    | { type: 'term'; vocabulary: string }
    | { type: 'equals'; field: string }
    | { type: 'range'; field: string };
}

/** How a page shows one exposed filter, with what visitors chose. */
export interface Control {
  key: string;
  label: string;
  input: 'text' | 'select' | 'number' | 'date' | 'range';
  value: string;
  value_to: string;
  /** For `select`, the choices. For `range`, one choice that says `date` or `number`. */
  options: { value: string; label: string }[];
}

export type Display =
  | { type: 'teasers' }
  | { type: 'list'; columns: Column[] }
  | { type: 'table'; columns: Column[] };

export type Column =
  | { kind: 'title' | 'created' | 'updated' | 'type' }
  | { kind: 'field'; name: string }
  | { kind: 'referenced'; via: string; field: string };

/** What a column shows for one result. */
export type Cell =
  | { kind: 'text'; text: string }
  | { kind: 'link' | 'url'; text: string; url: string }
  | { kind: 'image'; src: string; alt: string }
  | { kind: 'date' | 'date_time'; value: string }
  | { kind: 'list'; cells: Cell[] }
  | { kind: 'empty' };

export interface Row {
  node: number;
  cells: Cell[];
  group: Cell | null;
}

/** A column as it is being edited: what it shows, and for content that is referenced, which field. */
export interface ColumnRow {
  key: string;
  target: string;
}

export const toColumnRow = (column: Column): ColumnRow => {
  switch (column.kind) {
    case 'field':
      return { key: `field:${column.name}`, target: '' };
    case 'referenced':
      return { key: `via:${column.via}`, target: column.field };
    default:
      return { key: column.kind, target: '' };
  }
};

export function toColumn({ key, target }: ColumnRow): Column {
  if (key.startsWith('field:')) return { kind: 'field', name: key.slice('field:'.length) };
  if (key.startsWith('via:')) {
    return { kind: 'referenced', via: key.slice('via:'.length), field: target };
  }
  return { kind: key as 'title' | 'created' | 'updated' | 'type' };
}

/** The fields of the content that a reference field may refer to, and its title. */
export function targetFields(type: ContentType | undefined, via: string, types: ContentType[]) {
  const reference = type?.fields.find(({ name }) => name === via);
  const allowed = types.filter(
    ({ id }) => !reference?.content_types?.length || reference.content_types.includes(id),
  );
  const fields = new Map<string, string>();
  for (const { fields: own } of allowed) {
    for (const { name, label, field_type } of own) {
      if (field_type !== 'content' && !fields.has(name)) fields.set(name, label);
    }
  }
  return [{ name: 'title', label: 'Title' }].concat(
    [...fields].map(([name, label]) => ({ name, label })),
  );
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
  input: 'term' | 'text' | 'number' | 'yes_no' | 'date' | 'datetime' | 'option';
  /** For `option`: what to choose from. */
  options?: ListOption[];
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
    {
      id: 'keywords',
      label: 'Has the words',
      input: 'text',
      make: (text) => ({ test: 'keywords', text }),
    },
  ];
  for (const { name: field, label, field_type, options } of type?.fields ?? []) {
    const add = (
      test: 'contains' | 'equals' | 'at_least' | 'at_most',
      words: string,
      input: FilterKind['input'],
      make: FilterKind['make'],
      options?: ListOption[],
    ) => kinds.push({ id: `${test}:${field}`, label: `${label} ${words}`, input, make, options });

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
    if (field_type === 'email' || field_type === 'list') {
      const make = (value: string): Filter => ({
        test: 'equals',
        field,
        value: { type: 'text', value },
      });
      if (field_type === 'list') add('equals', 'is', 'option', make, options ?? []);
      else add('equals', 'is', 'text', make);
    }
    if (field_type === 'date') {
      const make = (value: string): Filter => ({
        test: 'equals',
        field,
        value: { type: 'date', value },
      });
      add('equals', 'is', 'date', make);
      add('at_least', 'is on or after', 'date', (value) => ({ test: 'at_least', field, value }));
      add('at_most', 'is on or before', 'date', (value) => ({ test: 'at_most', field, value }));
    }
    if (field_type === 'date_time') {
      const bound = (test: 'at_least' | 'at_most') => (value: string) =>
        ({ test, field, value: inputToMoment(value) }) as Filter;
      add('at_least', 'is at or after', 'datetime', bound('at_least'));
      add('at_most', 'is at or before', 'datetime', bound('at_most'));
    }
    if (field_type === 'decimal') {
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
    case 'keywords':
      return { kind: 'keywords', value: filter.text };
    case 'contains':
      return { kind: `contains:${filter.field}`, value: filter.text };
    case 'equals':
      // Filters cannot test links, which are the only values that are not plain.
      return { kind: `equals:${filter.field}`, value: filter.value.value as Input };
    default: {
      // Moments are edited in the editor's time zone.
      const value =
        typeof filter.value === 'string' && /T.*Z$/.test(filter.value)
          ? momentToInput(filter.value)
          : filter.value;
      return { kind: `${filter.test}:${filter.field}`, value };
    }
  }
}

export const isComplete = ({ value }: FilterRow) =>
  value !== null && value !== undefined && value !== '';
