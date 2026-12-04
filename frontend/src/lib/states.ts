import type { State } from './types';

export const stateNames: Record<State, string> = {
  draft: 'Draft',
  review: 'In review',
  published: 'Published',
  archived: 'Archived',
};

/** Where a version of moderated content is, and where it can go. */
export interface Moderation {
  revision: number;
  state: State;
  changes: State[];
  /** Why this version was saved. */
  note: string | null;
  /** State of a newer version that is waiting. */
  draft?: State;
  /** Address of the live page, if this is the version that is waiting. */
  live?: string;
}
