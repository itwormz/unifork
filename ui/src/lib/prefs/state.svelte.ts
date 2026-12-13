// Per-browser view settings as reactive state: reading them inside a template
// or `$derived` re-runs it when they change (V1).

export type Lang = "ru" | "en";
export type Theme = "system" | "light" | "dark";

export const view = $state<{ lang: Lang; theme: Theme }>({ lang: "en", theme: "system" });
