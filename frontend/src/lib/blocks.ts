export type Region = 'header' | 'sidebar' | 'footer';

export interface BlockLink {
  label: string;
  url: string;
  children?: BlockLink[];
}

/** A block on the page. Each component has its own props. */
export interface ShownBlock {
  title: string;
  region: Region;
  component: string;
  props: { links?: BlockLink[]; more?: string; html?: string };
}

/** A block as it is being placed. */
export interface PlacedBlock {
  title: string;
  region: Region;
  block_type: string;
  settings: any;
  show: { paths: string[]; content_types: string[]; roles: string[] };
}

export interface Option {
  id: string;
  name: string;
}

export interface BlockOptions {
  blockTypes: Option[];
  menus: Option[];
  views: Option[];
  contentTypes: Option[];
  roles: Option[];
}
