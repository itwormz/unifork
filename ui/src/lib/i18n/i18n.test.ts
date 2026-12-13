import { afterEach, expect, test, vi } from "vitest";
import { savePref } from "../prefs/prefs";
import { en, enForms } from "./en";
import { ru, ruForms } from "./ru";
import { detectLang, lang, plural, t, words } from "./index";

const placeholders = (text: string) => [...text.matchAll(/\{(\w+)\}/g)].map((m) => m[1]).sort();

test("dictionaries_have_the_same_keys", () => {
  expect(Object.keys(en).sort()).toEqual(Object.keys(ru).sort());
  expect(Object.keys(enForms).sort()).toEqual(Object.keys(ruForms).sort());
  for (const key of Object.keys(ru) as (keyof typeof ru)[]) {
    expect(en[key], key).not.toBe("");
    expect(ru[key], key).not.toBe("");
    // Both languages fill in the same values.
    expect(placeholders(en[key]), key).toEqual(placeholders(ru[key]));
  }
  for (const key of Object.keys(ruForms) as (keyof typeof ruForms)[]) {
    expect(ruForms[key], key).toHaveLength(3);
    expect(enForms[key], key).toHaveLength(2);
  }
});

test("no_cyrillic_outside_ru_dictionary", () => {
  const sources = import.meta.glob(
    ["/src/**/*.svelte", "/src/**/*.ts", "!/src/**/*.test.ts", "!/src/lib/i18n/ru.ts"],
    { query: "?raw", import: "default", eager: true },
  ) as Record<string, string>;
  expect(Object.keys(sources).length).toBeGreaterThan(20);
  expect(Object.keys(sources)).toContain("/src/App.svelte");
  const hits = Object.entries(sources).flatMap(([file, text]) =>
    text.split("\n").flatMap((line, i) => (/[А-Яа-яЁё]/.test(line) ? [`${file}:${i + 1}: ${line.trim()}`] : [])),
  );
  expect(hits).toEqual([]);
});

test("plural_ru_and_en", () => {
  lang.set("ru");
  expect([1, 2, 5, 11, 12, 21, 22, 25, 111].map((n) => plural(n, words.rule))).toEqual([
    "правило",
    "правила",
    "правил",
    "правил",
    "правил",
    "правило",
    "правила",
    "правил",
    "правил",
  ]);
  expect(t("queue.toRouter", { rules: 2, rulesWord: plural(2, words.rule), records: 5, recordsWord: plural(5, words.record) })).toBe(
    "В роутер: 2 правила (5 записей)",
  );

  lang.set("en");
  expect([0, 1, 2, 11, 21].map((n) => plural(n, words.rule))).toEqual(["rules", "rule", "rules", "rules", "rules"]);
  expect(t("queue.toRouter", { rules: 1, rulesWord: plural(1, words.rule), records: 1, recordsWord: plural(1, words.record) })).toBe(
    "To the router: 1 rule (1 entry)",
  );
  lang.set("ru");
});

afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  localStorage.clear();
  lang.set("ru");
});

test("language_is_saved_then_russian_browser_then_english", () => {
  localStorage.clear();
  vi.spyOn(navigator, "language", "get").mockReturnValue("ru-RU");
  expect(detectLang()).toBe("ru");
  savePref("lang", "en");
  expect(detectLang()).toBe("en");
  localStorage.clear();
  vi.spyOn(navigator, "language", "get").mockReturnValue("de-DE");
  expect(detectLang()).toBe("en");
  vi.spyOn(navigator, "language", "get").mockReturnValue("en-US");
  expect(detectLang()).toBe("en");
  lang.set("en");
  expect(document.documentElement.lang).toBe("en");
  lang.set("ru");
  expect(document.documentElement.lang).toBe("ru");
});

test("language_survives_missing_storage", () => {
  vi.stubGlobal("localStorage", undefined);
  expect(() => lang.set("en")).not.toThrow();
  expect(lang.current).toBe("en");
  lang.set("ru");
  vi.unstubAllGlobals();
  const refusing = {
    getItem: () => {
      throw new Error("denied");
    },
    setItem: () => {
      throw new Error("denied");
    },
  };
  vi.stubGlobal("localStorage", refusing);
  vi.spyOn(navigator, "language", "get").mockReturnValue("de-DE");
  expect(detectLang()).toBe("en");
});
