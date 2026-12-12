import { afterEach, beforeEach, expect, test, vi } from "vitest";
import tokens from "../../styles/tokens.css?raw";
import { initTheme, loadPref, savePref, setTheme, theme } from "./prefs";

const root = () => document.documentElement;

beforeEach(() => localStorage.clear());

afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  root().removeAttribute("data-theme");
  localStorage.clear();
});

test("prefs_survive_missing_storage", () => {
  // No storage at all (blocked site data).
  vi.stubGlobal("localStorage", undefined);
  expect(loadPref("theme", "system")).toBe("system");
  expect(() => savePref("theme", "dark")).not.toThrow();
  expect(() => setTheme("dark")).not.toThrow();
  expect(root().getAttribute("data-theme")).toBe("dark");
  vi.unstubAllGlobals();

  // Storage that refuses every call (private mode, quota).
  const refusing = {
    getItem: () => {
      throw new Error("denied");
    },
    setItem: () => {
      throw new Error("denied");
    },
  };
  vi.stubGlobal("localStorage", refusing);
  expect(loadPref("order", [1, 2])).toEqual([1, 2]);
  expect(() => savePref("order", [2, 1])).not.toThrow();
  vi.unstubAllGlobals();

  // A value that is not JSON falls back too.
  localStorage.setItem("unifork.theme", "{broken");
  expect(loadPref("theme", "system")).toBe("system");
});

test("theme_sets_data_attribute", () => {
  setTheme("dark");
  expect(root().getAttribute("data-theme")).toBe("dark");
  expect(theme.current).toBe("dark");
  setTheme("light");
  expect(root().getAttribute("data-theme")).toBe("light");
  setTheme("system");
  expect(root().hasAttribute("data-theme")).toBe(false);

  // The saved choice comes back on the next start.
  setTheme("dark");
  root().removeAttribute("data-theme");
  initTheme();
  expect(root().getAttribute("data-theme")).toBe("dark");

  // Both explicit themes override the system one in the tokens.
  expect(tokens).toContain(':root[data-theme="dark"]');
  expect(tokens).toContain(':root[data-theme="light"]');
});
