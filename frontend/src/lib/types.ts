export type FieldValue =
  | { type: 'text' | 'html'; value: string }
  | { type: 'int' | 'float' | 'ref'; value: number | null }
  | { type: 'bool'; value: boolean };

export type State = 'draft' | 'review' | 'published' | 'archived';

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
  /** Where the important part of an image is, from 0 to 1 from the top left. */
  focalPoint?: [number, number];
}

export interface RevisionSummary {
  id: number;
  title: string;
  state: State;
  author: string | null;
  created: number;
  note: string;
  isCurrent: boolean;
}

export interface NodeSummary {
  id: number;
  title: string;
  url: string;
  type: string;
  state: State;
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
  image_style?: string | null;
}

export interface ImageStyle {
  id: string;
  label: string;
  width: number;
  height: number | null;
  crop: boolean;
}

export interface Vocabulary {
  id: string;
  label: string;
}

export interface ContentType {
  id: string;
  label: string;
  moderated: boolean;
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
  canManageImageStyles: boolean;
  canManageMenus: boolean;
  canManageBlocks: boolean;
  canManageSite: boolean;
  canManagePermissions: boolean;
  canManagePeople: boolean;
}

/** Messages by form field. */
export type Errors = Record<string, string>;
