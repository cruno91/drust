export type FieldValue =
  | { type: 'text' | 'html'; value: string }
  | { type: 'int' | 'float' | 'ref'; value: number | null }
  | { type: 'bool'; value: boolean };

export interface ShownField {
  label: string;
  formatter: string;
  values: FieldValue[];
  terms: { name: string; url: string }[];
  media: MediaItem[];
}

/** A file in the library. `alt`, `width` and `height` are only for images. */
export interface MediaItem {
  id: number;
  name: string;
  url: string;
  thumbnail: string | null;
  srcset: string;
  alt: string | null;
  width: number | null;
  height: number | null;
  bytes: number;
}

export interface RevisionSummary {
  id: number;
  title: string;
  published: boolean;
  author: string | null;
  created: number;
  isCurrent: boolean;
}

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
  /** Terms to choose from. */
  options: { id: number; name: string }[];
}

export interface FieldDefinition {
  name: string;
  label: string;
  field_type: string;
  required: boolean;
  multiple: boolean;
  vocabulary: string | null;
}

export interface Vocabulary {
  id: string;
  label: string;
}

export interface ContentType {
  id: string;
  label: string;
  fields: FieldDefinition[];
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
  canManageTerms: boolean;
  canManageViews: boolean;
  canBrowseMedia: boolean;
  canManageMenus: boolean;
  canManageBlocks: boolean;
  canManageSite: boolean;
  canManagePermissions: boolean;
  canManagePeople: boolean;
}

/** Messages by form field. */
export type Errors = Record<string, string>;
