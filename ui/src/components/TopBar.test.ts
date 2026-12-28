import { fireEvent, render, screen, within } from "@testing-library/svelte";
import { expect, test, vi } from "vitest";
import TopBar from "./TopBar.svelte";
import { ApiError } from "../lib/server/api";
import { modals } from "../lib/shell/modals";
import { toasts } from "../lib/shell/toast.svelte";

const base = { title: "Карта", online: true, age: 12, pending: 3, onApply: () => {}, ondiscard: () => {} };

test("shows_title_status_and_pending", async () => {
  const onApply = vi.fn();
  render(TopBar, { ...base, onApply });
  expect(screen.getByRole("heading", { name: "Карта" })).toBeTruthy();
  expect(screen.getByText("Роутер на связи")).toBeTruthy();
  await fireEvent.click(screen.getByRole("button", { name: "Применить · 3" }));
  expect(onApply).toHaveBeenCalledOnce();
});

test("apply_is_disabled_without_drafts_and_offline_is_told", () => {
  render(TopBar, { ...base, online: false, age: null, pending: 0 });
  expect(screen.getByText("Нет связи")).toBeTruthy();
  expect((screen.getByRole("button", { name: "Применить · 0" }) as HTMLButtonElement).disabled).toBe(true);
});

test("discard_is_disabled_without_drafts", () => {
  render(TopBar, { ...base, pending: 0 });
  expect((screen.getByRole("button", { name: "Отменить" }) as HTMLButtonElement).disabled).toBe(true);
});

test("discard_asks_then_posts_and_reloads", async () => {
  const ondiscard = vi.fn();
  const api = { discard: vi.fn(async () => {}) };
  render(TopBar, { ...base, ondiscard, api });
  await fireEvent.click(screen.getByRole("button", { name: "Отменить" }));
  const dialog = await screen.findByRole("dialog", { name: "Сбросить черновики?" });
  expect(within(dialog).getByText("Все неприменённые правки будут удалены. Роутер не изменится.")).toBeTruthy();
  await fireEvent.click(within(dialog).getByRole("button", { name: "Сбросить" }));
  expect(api.discard).toHaveBeenCalledOnce();
  expect(ondiscard).toHaveBeenCalledOnce();
  expect(screen.queryByRole("dialog")).toBeNull();
});

test("discard_refused_by_the_router_names_the_destinations_and_the_way_out", async () => {
  vi.useFakeTimers();
  try {
    const api = { discard: vi.fn(async () => Promise.reject(new ApiError(409, "x", [3, 42], "diverged"))) };
    render(TopBar, { ...base, api, titles: { 3: "kalshi.com" } });
    await fireEvent.click(screen.getByRole("button", { name: "Отменить" }));
    await fireEvent.click(within(await screen.findByRole("dialog")).getByRole("button", { name: "Сбросить" }));
    await vi.advanceTimersByTimeAsync(0);
    const text = toasts.map((x) => x.text).join("");
    expect(text).toContain("kalshi.com; №42");
    expect(text).toContain("Примените их");
    // Long enough to read, then gone.
    await vi.advanceTimersByTimeAsync(10000);
    expect(toasts).toHaveLength(1);
    await vi.advanceTimersByTimeAsync(5000);
    expect(toasts).toHaveLength(0);
  } finally {
    vi.useRealTimers();
  }
});

test("decisions_show_a_count_and_open_the_object", async () => {
  const onopen = vi.fn();
  render(TopBar, { ...base, decisions: [{ key: "destination:3", title: "Видео" }], onopen });
  const pill = screen.getByRole("button", { name: "Нужно решение · 1" });
  expect(pill.getAttribute("aria-expanded")).toBe("false");
  await fireEvent.click(pill);
  await fireEvent.click(screen.getByRole("button", { name: /Видео/ }));
  expect(onopen).toHaveBeenCalledWith("destination:3");
  expect(screen.queryByRole("button", { name: /Видео/ })).toBeNull();
});

test("the_decisions_list_gives_the_focus_back_and_counts_as_a_layer", async () => {
  render(TopBar, { ...base, decisions: [{ key: "destination:3", title: "Видео" }], onopen: vi.fn() });
  const pill = screen.getByRole("button", { name: "Нужно решение · 1" });
  await fireEvent.click(pill);
  // Open over a drawer, the list takes Escape before the drawer.
  expect(modals.open).toBe(1);
  const item = screen.getByRole("button", { name: /Видео/ });
  item.focus();
  await fireEvent.keyDown(item, { key: "Escape" });
  expect(screen.queryByRole("button", { name: /Видео/ })).toBeNull();
  expect(document.activeElement).toBe(pill);
  expect(modals.open).toBe(0);

  // A chosen decision leaves the focus on the pill, for the drawer to give back.
  await fireEvent.click(pill);
  await fireEvent.click(screen.getByRole("button", { name: /Видео/ }));
  expect(document.activeElement).toBe(pill);
});

test("escape_closes_the_decisions_list_and_nothing_under_it", async () => {
  render(TopBar, { ...base, decisions: [{ key: "destination:3", title: "Видео" }], onopen: vi.fn() });
  const pill = screen.getByRole("button", { name: "Нужно решение · 1" });
  // The map clears its selection, and with it the drawer, on an Escape nobody handled.
  for (const target of [() => screen.getByRole("button", { name: /Видео/ }), () => pill]) {
    await fireEvent.click(pill);
    const handled = !(await fireEvent.keyDown(target(), { key: "Escape" }));
    expect(handled).toBe(true);
    expect(screen.queryByRole("button", { name: /Видео/ })).toBeNull();
  }
  // With the list closed, Escape is the page's again.
  expect(await fireEvent.keyDown(pill, { key: "Escape" })).toBe(true);
  // A click focuses the button, as Safari does not, so the list's Escape reaches it.
  pill.blur();
  await fireEvent.click(pill);
  expect(document.activeElement).toBe(pill);
});

test("the_decisions_list_opens_in_the_top_layer", async () => {
  render(TopBar, { ...base, decisions: [{ key: "destination:3", title: "Видео" }], onopen: vi.fn() });
  await fireEvent.click(screen.getByRole("button", { name: "Нужно решение · 1" }));
  // A popover lies above the drawer without a z-index.
  const panel = screen.getByRole("button", { name: /Видео/ }).closest<HTMLElement>("[popover]");
  expect(panel?.dataset.shown).toBe("");
});

test("no_decisions_no_pill", () => {
  render(TopBar, base);
  expect(screen.queryByRole("button", { name: /Нужно решение/ })).toBeNull();
});

test("discard_cancel_keeps_drafts", async () => {
  const api = { discard: vi.fn() };
  render(TopBar, { ...base, api });
  await fireEvent.click(screen.getByRole("button", { name: "Отменить" }));
  const dialog = await screen.findByRole("dialog", { name: "Сбросить черновики?" });
  await fireEvent.click(within(dialog).getByRole("button", { name: "Отмена" }));
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(api.discard).not.toHaveBeenCalled();
});

test("apply_stays_rightmost", () => {
  const { container } = render(TopBar, base);
  const buttons = [...container.querySelectorAll("header button")];
  expect(buttons.at(-1)?.textContent).toContain("Применить");
});

test("old_bell_gear_and_standalone_logout_are_gone", () => {
  render(TopBar, base);
  expect(screen.queryByRole("button", { name: "Настройки" })).toBeNull();
  expect(screen.queryByRole("button", { name: "Журнал" })).toBeNull();
  expect(screen.queryByRole("button", { name: "Выйти" })).toBeNull();
  expect(screen.queryByRole("button", { name: "Меню пользователя" })).toBeNull();
});

test("menu_button_only_when_asked", async () => {
  const onmenu = vi.fn();
  const { unmount } = render(TopBar, { ...base, onmenu });
  const button = screen.getByRole("button", { name: "Меню" });
  await fireEvent.click(button);
  // The rail gives the focus back to the button that opened it.
  expect(onmenu).toHaveBeenCalledExactlyOnceWith(button);
  unmount();
  render(TopBar, base);
  expect(screen.queryByRole("button", { name: "Меню" })).toBeNull();
});
