import type { State, StateChange } from './types';

/** A name for a state, for places that do not know what its workflow calls it. */
export function stateName(state: State): string {
  const name = state.replaceAll('_', ' ');
  return name.charAt(0).toUpperCase() + name.slice(1);
}

/** Where a version of moderated content is, and where it can go. */
export interface Moderation {
  revision: number;
  state: State;
  /** What the workflow calls the state. */
  stateLabel: string;
  changes: StateChange[];
  /** Why this version was saved. */
  note: string | null;
  /** State of a newer version that is waiting. */
  draft?: State;
  draftLabel?: string;
  /** Address of the live page, if this is the version that is waiting. */
  live?: string;
}
