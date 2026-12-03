export type FieldValue =
  | { type: 'text'; value: string }
  | { type: 'int' | 'float' | 'ref'; value: number | null }
  | { type: 'bool'; value: boolean };

export interface NodeSummary {
  id: number;
  title: string;
  url: string;
  type: string;
  published: boolean;
  created: number;
}

export interface FormField {
  name: string;
  label: string;
  required: boolean;
  multiple: boolean;
  widget: string;
}

export interface Role {
  id: string;
  label: string;
  isAdmin: boolean;
  isBuiltIn: boolean;
  permissions: string[];
}

export interface CurrentUser {
  name: string;
  canManageTypes: boolean;
  canManagePermissions: boolean;
  canManagePeople: boolean;
}

/** Messages by form field. */
export type Errors = Record<string, string>;
