import { render, screen } from "@testing-library/svelte";
import { expect, test } from "vitest";
import { model } from "../tests/fixtures/model";
import JournalScreen from "./screens/JournalScreen.svelte";
import Skeleton from "./ui/Skeleton.svelte";
import StatusLine from "./components/StatusLine.svelte";
import tokens from "./styles/tokens.css?raw";

// Every stylesheet and component, read as text at build time (no node:fs in this project).
const sources = import.meta.glob<string>("/src/**/*.{svelte,css}", { query: "?raw", import: "default", eager: true });

test("status_line_has_no_draft_count", () => {
  // The count is on «Применить · N»; the line keeps stale addresses and storage.
  render(StatusLine, { model: model() });
  expect(screen.queryByText(/Черновики/)).toBeNull();
  expect(screen.getByText("Устаревшие адреса: 1")).toBeTruthy();
  expect(screen.getByText("Хранилище: том подключён")).toBeTruthy();
});

test("scroll_areas_have_stable_gutter", () => {
  // A rule that makes a box scroll also reserves the scrollbar's place: nothing shifts when it appears.
  const bare: string[] = [];
  for (const [file, text] of Object.entries(sources)) {
    for (const rule of text.matchAll(/\{([^{}]*overflow(?:-[xy])?:\s*(?:auto|scroll)[^{}]*)\}/g)) {
      if (!/scrollbar-gutter:\s*stable/.test(rule[1])) bare.push(file);
    }
  }
  expect(bare).toEqual([]);
  // The page itself scrolls too.
  expect(tokens).toMatch(/html\s*\{[^}]*scrollbar-gutter:\s*stable/);
});

test("no_old_tokens_left", () => {
  const old = ["background", "foreground", "border", "muted-foreground", "secondary", "radius"];
  for (const name of old) {
    expect(tokens, name).not.toMatch(new RegExp(`--${name}\\s*:`));
    const users = Object.entries(sources)
      .filter(([, text]) => new RegExp(`var\\(--${name}[,)]`).test(text))
      .map(([file]) => file);
    expect(users, name).toEqual([]);
  }
  // Colours are written once: the light values are not repeated for the system and the chosen theme.
  expect(tokens.match(/--card:/g)).toHaveLength(1);
});

test("loading_placeholders_keep_the_size_of_what_they_replace", () => {
  const { container } = render(Skeleton, { rows: 3, height: 32, label: "Загружаем…" });
  const blocks = container.querySelectorAll<HTMLElement>(".block");
  expect(blocks).toHaveLength(3);
  for (const b of blocks) expect(b.style.height).toBe("32px");
  // The words stay for a screen reader and for whoever waits on them.
  expect(screen.getByText("Загружаем…")).toBeTruthy();
});

test("a_skeleton_with_no_rows_still_draws_one_block", () => {
  const { container } = render(Skeleton, { rows: 0, height: 18, label: "Проверяем…" });
  expect(container.querySelectorAll(".block")).toHaveLength(1);
});

test("skeleton_gap_follows_the_list_it_stands_in_for", () => {
  const { container } = render(Skeleton, { rows: 2, height: 10, label: "x" });
  expect(container.querySelector<HTMLElement>(".skeleton")!.style.gap).toBe("8px");
  const flush = render(Skeleton, { rows: 2, height: 10, gap: 0, label: "y" });
  expect(flush.container.querySelector<HTMLElement>(".skeleton")!.style.gap).toBe("0px");
  // The journal's rows touch each other, so its placeholder does too.
  const api = { events: () => new Promise<never>(() => {}) };
  const journal = render(JournalScreen, { model: model(), api });
  expect(journal.container.querySelector<HTMLElement>(".skeleton")!.style.gap).toBe("0px");
});
