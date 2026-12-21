const format = new Intl.DateTimeFormat('en', { dateStyle: 'medium', timeZone: 'UTC' });

/** Formats a Unix time the same way on the server and in every browser. */
export const formatDate = (seconds: number) => format.format(seconds * 1000);

const dateOnly = new Intl.DateTimeFormat('en', { dateStyle: 'long', timeZone: 'UTC' });
const dateAndTime = new Intl.DateTimeFormat('en', { dateStyle: 'long', timeStyle: 'short' });

/** A date like `2026-12-04`. It is a calendar day, so it is the same in every time zone. */
export function formatDay(day: string) {
  const date = new Date(`${day}T00:00:00Z`);
  return Number.isNaN(date.getTime()) ? day : dateOnly.format(date);
}

/** A moment like `2026-12-04T10:30:00Z`, in the viewer's time zone. */
export function formatMoment(moment: string) {
  const date = new Date(moment);
  return Number.isNaN(date.getTime()) ? moment : dateAndTime.format(date);
}

const pad = (number: number) => String(number).padStart(2, '0');

/** What a `datetime-local` input shows for a moment, in the editor's time zone. */
export function momentToInput(moment: string) {
  const date = new Date(moment);
  if (Number.isNaN(date.getTime())) return '';
  const day = `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;
  return `${day}T${pad(date.getHours())}:${pad(date.getMinutes())}`;
}

/** The moment, in UTC, for what a `datetime-local` input holds. */
export function inputToMoment(input: string) {
  const date = new Date(input);
  return input && !Number.isNaN(date.getTime())
    ? date.toISOString().replace(/\.\d+Z$/, 'Z')
    : '';
}
