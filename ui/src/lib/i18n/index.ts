// Interface texts in Russian and English (V6). `t()` and `plural()` read the
// current language from reactive state, so templates and `$derived` values
// that call them, directly or through lib helpers, follow a language switch.

import { en, enForms } from "./en";
import { ru, ruForms } from "./ru";
import { loadPref, savePref } from "../prefs/prefs";
import { view, type Lang } from "../prefs/state.svelte";

export type { Lang };
export type Key = keyof typeof ru;
export type FormKey = keyof typeof ruForms;

const DICTIONARIES: Record<Lang, Record<Key, string>> = { ru, en };

/** A text worded when it is shown, so a stored message follows a language switch. */
export type Wording = () => string;

/** Whether `key` is a text of the dictionaries, e.g. one built from a server code. */
export const isKey = (key: string): key is Key => Object.hasOwn(ru, key);

/** The text for `key` in the current language, with `{name}` filled from `params`. */
export function t(key: Key, params?: Record<string, string | number>): string {
  const text = DICTIONARIES[view.lang][key];
  if (!params) return text;
  return text.replace(/\{(\w+)\}/g, (whole, name: string) => (name in params ? String(params[name]) : whole));
}

/** Which form a count takes: Russian one/few/many, English one/other. */
const RULES: Record<Lang, (n: number) => number> = {
  ru: (n) => {
    const last = n % 10;
    const tens = n % 100;
    if (last === 1 && tens !== 11) return 0;
    if (last >= 2 && last <= 4 && (tens < 12 || tens > 14)) return 1;
    return 2;
  },
  en: (n) => (n === 1 ? 0 : 1),
};

/** The noun form for `n` in the current language. */
export function plural(n: number, forms: Record<Lang, readonly string[]>): string {
  const list = forms[view.lang];
  return list[Math.min(RULES[view.lang](Math.abs(n)), list.length - 1)];
}

/** Noun forms from both dictionaries, for `plural()`. */
export const words = {} as Record<FormKey, Record<Lang, readonly string[]>>;
for (const k of Object.keys(ruForms) as FormKey[]) words[k] = { ru: ruForms[k], en: enForms[k] };

function applyLang(next: Lang) {
  view.lang = next;
  document.documentElement.lang = next;
}

/** The current language; `set` switches and remembers it. */
export const lang = {
  get current(): Lang {
    return view.lang;
  },
  set(next: Lang): void {
    applyLang(next);
    savePref("lang", next);
  },
};

/** The saved language, else English for an English browser, else Russian. */
export function detectLang(): Lang {
  const saved = loadPref<unknown>("lang", null);
  if (saved === "ru" || saved === "en") return saved;
  let browser = "";
  try {
    browser = navigator.language ?? "";
  } catch {
    // No navigator: Russian.
  }
  return browser.toLowerCase().startsWith("en") ? "en" : "ru";
}

/** Applies the detected language at start-up without saving it. */
export function initLang(): void {
  applyLang(detectLang());
}
