// View settings of this browser (V1): kept in localStorage, never sent to the
// server. Storage may be missing or refuse calls; then defaults apply.

import { view, type Theme } from "./state.svelte";

export type { Theme };

const PREFIX = "unifork.";

/** The saved value, or `fallback` when there is none or storage is unavailable. */
export function loadPref<T>(key: string, fallback: T): T {
  try {
    const raw = localStorage.getItem(PREFIX + key);
    return raw === null ? fallback : (JSON.parse(raw) as T);
  } catch {
    return fallback;
  }
}

/** Saves `value`; does nothing when storage is unavailable. */
export function savePref<T>(key: string, value: T): void {
  try {
    localStorage.setItem(PREFIX + key, JSON.stringify(value));
  } catch {
    // No storage: the setting lasts until the page is reloaded.
  }
}

const isTheme = (v: unknown): v is Theme => v === "system" || v === "light" || v === "dark";

function applyTheme(next: Theme) {
  view.theme = next;
  const root = document.documentElement;
  if (next === "system") root.removeAttribute("data-theme");
  else root.setAttribute("data-theme", next);
}

/** The chosen theme; reactive. */
export const theme = {
  get current(): Theme {
    return view.theme;
  },
};

/** Switches the theme and remembers it; `system` follows the OS setting. */
export function setTheme(next: Theme): void {
  applyTheme(next);
  savePref("theme", next);
}

/** Applies the saved theme at start-up. */
export function initTheme(): void {
  const saved = loadPref<unknown>("theme", "system");
  applyTheme(isTheme(saved) ? saved : "system");
}
