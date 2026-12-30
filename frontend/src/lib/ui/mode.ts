/** Light, dark, or whatever the system uses. */
export type Mode = 'light' | 'dark' | 'system';

const YEAR = 60 * 60 * 24 * 365;

/** The mode the page has now. The server wrote it onto <html> from the cookie. */
export function currentMode(): Mode {
  if (typeof document === 'undefined') return 'system';
  const mode = document.documentElement.dataset.mode;
  return mode === 'light' || mode === 'dark' ? mode : 'system';
}

/** Changes the mode at once, and remembers it in a cookie for the server. */
export function setMode(mode: Mode) {
  const root = document.documentElement;
  if (mode === 'system') {
    delete root.dataset.mode;
    document.cookie = 'mode=; Path=/; Max-Age=0; SameSite=Lax';
  } else {
    root.dataset.mode = mode;
    document.cookie = `mode=${mode}; Path=/; Max-Age=${YEAR}; SameSite=Lax`;
  }
}
