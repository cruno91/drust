export interface LinkValue {
  url: string;
  title: string;
}

export interface MetaValue {
  title: string;
  description: string;
  noindex: boolean;
}

export type FieldValue =
  | { type: 'text' | 'html'; value: string }
  | { type: 'date' | 'date_time'; value: string }
  | { type: 'link'; value: LinkValue }
  | { type: 'meta'; value: MetaValue }
  | { type: 'int' | 'float' | 'ref'; value: number | null }
  | { type: 'bool'; value: boolean };

/** The ID of a state of a workflow. Content types without one use `draft` and `published`. */
export type State = string;

export interface ShownField {
  label: string;
  formatter: string;
  values: FieldValue[];
  terms: { name: string; url: string }[];
  media: MediaItem[];
  /** Content that a content reference field refers to and the visitor may view. */
  nodes: { title: string; url: string }[];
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
  /** What the state is called in the workflow. */
  stateLabel: string;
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
  /** What a list field offers. */
  choices: ListOption[];
  /** The content types a content reference may refer to. Empty means any. */
  contentTypes: string[];
}

export interface ListOption {
  key: string;
  label: string;
}

/** Content that a form refers to. */
export interface LinkedContent {
  id: number;
  title: string;
}

export interface FieldDefinition {
  name: string;
  label: string;
  field_type: string;
  required: boolean;
  multiple: boolean;
  vocabulary: string | null;
  /** Only for lists. */
  options?: ListOption[];
  /** Only for content references. No types means any type. */
  content_types?: string[];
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
  /** The ID of the workflow, if changes to content are moderated. */
  workflow?: string | null;
  /** Where a separate frontend shows a preview, with `{token}` and `{path}`. */
  preview_url?: string | null;
  fields: FieldDefinition[];
  /** How paths are made, such as `/blog/[year]/[title]`. */
  path_pattern?: string | null;
  seo?: { description_field?: string | null; image_field?: string | null; in_sitemap: boolean };
}

export interface Role {
  id: string;
  label: string;
  isAdmin: boolean;
  isBuiltIn: boolean;
  permissions: string[];
}

/** A link in the administration bar. The server only sends those that the visitor may use. */
export interface AdminLink {
  label: string;
  url: string;
  /** The label of its group in the sidebar. */
  group: string;
}

export interface CurrentUser {
  name: string;
  adminLinks: AdminLink[];
}

/** Messages by form field. */
export type Errors = Record<string, string>;

export interface WorkflowState {
  id: string;
  label: string;
  /** Visitors can see a version in this state. */
  published: boolean;
  /** Saving a version in this state makes it the live version. */
  live: boolean;
}

export interface Transition {
  id: string;
  label: string;
  from: string[];
  to: string;
}

export interface Workflow {
  id: string;
  label: string;
  states: WorkflowState[];
  transitions: Transition[];
  initial: string;
}

/** A button that gives a version another state. */
export interface StateChange {
  state: State;
  label: string;
  /** Whether visitors can see a version in this state. */
  published: boolean;
}

export interface Webhook {
  id: number;
  label: string;
  url: string;
  events: string[];
  content_types: string[];
  active: boolean;
}

export interface WebhookDelivery {
  id: number;
  event: { type?: string };
  status: number | null;
  error: string | null;
  duration_ms: number | null;
  at: string;
}
