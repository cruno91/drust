import type { State } from './types';

export const stateNames: Record<State, string> = {
  draft: 'Draft',
  review: 'In review',
  published: 'Published',
  archived: 'Archived',
};
