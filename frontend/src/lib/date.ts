const format = new Intl.DateTimeFormat('en', { dateStyle: 'medium', timeZone: 'UTC' });

/** Formats a Unix time the same way on the server and in every browser. */
export const formatDate = (seconds: number) => format.format(seconds * 1000);
