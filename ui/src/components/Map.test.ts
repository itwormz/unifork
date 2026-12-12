import { fireEvent, render, screen, within } from "@testing-library/svelte";
import { tick } from "svelte";
import { expect, test, vi } from "vitest";
import type { Selection } from "../lib/model/links";
import { model } from "../../tests/fixtures/model";
import MapView from "./Map.svelte";

/** A map whose parent keeps the selection, as `App` does. */
function mount(props: Record<string, unknown> = {}, m = model()) {
  const onselect = vi.fn((s: Selection | null) => view.rerender({ selected: s }));
  const view = render(MapView, { model: m, selected: null, onselect, onopen: () => {}, ...props });
  return { ...view, onselect };
}

const hit = (container: HTMLElement, from: string, to: string) =>
  container.querySelector<SVGPathElement>(`path.hit[data-from="${from}"][data-to="${to}"]`)!;
const cardEl = (container: HTMLElement, key: string) =>
  container.querySelector<HTMLButtonElement>(`[data-key="${key}"] > button.face`)!;
const line = (container: HTMLElement, from: string, to: string) =>
  container.querySelector<SVGPathElement>(`path.line[data-from="${from}"][data-to="${to}"]`)!;

test("map_shows_three_columns_of_cards", () => {
  const m = model();
  m.destinations[1].applied!.read_only = "rule-7";
  mount({}, m);

  for (const title of ["Кто", "Куда", "Через что"]) expect(screen.getByRole("heading", { name: title })).toBeTruthy();
  expect(screen.getByText("Рабочий")).toBeTruthy();
  expect(screen.getByText("WireGuard · подключён")).toBeTruthy();
  expect(screen.getByText("черновик")).toBeTruthy();
  expect(screen.getByText("только чтение")).toBeTruthy();
});

test("inert_destination_card_shows_it_wont_apply", () => {
  const m = model();
  m.destinations[0].applied!.groups = [];
  const { container } = mount({}, m);

  expect(within(cardEl(container, "destination:1")).getByText("не применится")).toBeTruthy();
  expect(within(cardEl(container, "destination:2")).queryByText("не применится")).toBeNull();
});

test("drawn_links_show_standby_numbers_and_shields", async () => {
  const m = model();
  Object.assign(m.destinations[0].applied!, { groups: [1, 2], exits: ["vpn2", "vpn1"], kill_switch: true });
  const { container } = mount({}, m);
  await tick();

  // vpn1 is connected and carries; vpn2 waits dashed.
  expect(line(container, "destination:1", "exit:vpn1").classList.contains("dashed")).toBe(false);
  expect(line(container, "destination:1", "exit:vpn2").classList.contains("dashed")).toBe(true);
  const order = (to: string) => container.querySelector(`.link[data-to="${to}"] .order`)?.textContent;
  expect(order("exit:vpn2")).toBe("1");
  expect(order("exit:vpn1")).toBe("2");
  // One exit has no number.
  expect(order("exit:wan1")).toBeUndefined();
  const shield = (from: string, to: string) => container.querySelector(`.link[data-from="${from}"][data-to="${to}"] .shield`);
  // A Kill Switch earns a shield, on the destination-to-exit links only,
  // once per destination: on the carrying exit's link, not stacked on the standby one.
  expect(shield("destination:1", "exit:vpn1")).not.toBeNull();
  expect(shield("destination:1", "exit:vpn2")).toBeNull();
  expect(shield("destination:2", "exit:vpn1")).not.toBeNull();
  expect(shield("destination:3", "exit:vpn2")).toBeNull();
  expect(shield("group:1", "destination:1")).toBeNull();
});

test("every_arrow_selects_its_link", async () => {
  const m = model();
  Object.assign(m.destinations[0].applied!, { groups: [1, 2], exits: ["vpn1", "vpn2"] });
  const { container, onselect } = mount({}, m);
  await tick();

  const arrows: [string, string, { destination: number; group?: number; exit?: string }][] = [
    ["group:1", "destination:1", { destination: 1, group: 1 }],
    ["group:2", "destination:1", { destination: 1, group: 2 }],
    ["destination:1", "exit:vpn1", { destination: 1, exit: "vpn1" }],
    ["destination:1", "exit:vpn2", { destination: 1, exit: "vpn2" }],
  ];
  for (const [from, to, link] of arrows) {
    expect(hit(container, from, to).getAttribute("aria-label")).toBe("Офис");
    await fireEvent.click(hit(container, from, to));
    expect(onselect).toHaveBeenLastCalledWith({ kind: "link", link });
  }
  expect(screen.queryByRole("menu")).toBeNull();
});

test("selecting_a_link_lights_only_it", async () => {
  const { container } = mount();
  await tick();
  await fireEvent.click(hit(container, "group:1", "destination:1"));
  expect(line(container, "group:1", "destination:1").classList.contains("lit")).toBe(true);
  expect(line(container, "group:1", "destination:1").classList.contains("dim")).toBe(false);
  const others = [...container.querySelectorAll("path.line")].filter(
    (l) => !(l.getAttribute("data-from") === "group:1" && l.getAttribute("data-to") === "destination:1"),
  );
  expect(others.length).toBeGreaterThan(3);
  for (const other of others) {
    expect(other.classList.contains("dim")).toBe(true);
    expect(other.classList.contains("lit")).toBe(false);
  }
});

test("click_selects_a_card_and_lights_its_links", async () => {
  const onopen = vi.fn();
  const { container, onselect } = mount({ onopen });
  await tick();

  const phones = cardEl(container, "group:1");
  await fireEvent.click(phones);
  expect(onselect).toHaveBeenCalledWith({ kind: "card", key: "group:1" });
  expect(phones.getAttribute("aria-pressed")).toBe("true");
  expect(onopen).not.toHaveBeenCalled();
  // The links of group 1 stand out; the others fade.
  expect(line(container, "group:1", "destination:1").classList.contains("dim")).toBe(false);
  expect(line(container, "group:2", "destination:2").classList.contains("dim")).toBe(true);

  // Clicking it again changes nothing and opens nothing.
  await fireEvent.click(phones);
  expect(phones.getAttribute("aria-pressed")).toBe("true");
  expect(onopen).not.toHaveBeenCalled();
});

test("double_click_selects_then_opens_once", async () => {
  const onopen = vi.fn();
  const { container, onselect } = mount({ onopen });
  const phones = cardEl(container, "group:1");

  // The browser sends click, click, dblclick.
  await fireEvent.click(phones);
  await fireEvent.click(phones);
  await fireEvent.dblClick(phones);
  expect(onopen).toHaveBeenCalledTimes(1);
  expect(onopen).toHaveBeenCalledWith("group:1");
  expect(phones.getAttribute("aria-pressed")).toBe("true");
  for (const [s] of onselect.mock.calls) expect(s).toEqual({ kind: "card", key: "group:1" });
});

test("click_on_empty_board_and_escape_deselect", async () => {
  const { container, onselect } = mount({ selected: { kind: "card", key: "group:1" } });
  await tick();
  const board = container.querySelector(".board")!;

  // A card, a link and a port are not empty places.
  await fireEvent.click(cardEl(container, "group:2"));
  await fireEvent.click(container.querySelector(".port")!);
  expect(onselect).toHaveBeenCalledTimes(1);
  await fireEvent.click(hit(container, "group:1", "destination:1"));
  expect(onselect).toHaveBeenLastCalledWith({ kind: "link", link: { destination: 1, group: 1 } });
  expect(onselect).toHaveBeenCalledTimes(2);

  await fireEvent.click(board);
  expect(onselect).toHaveBeenLastCalledWith(null);

  await fireEvent.click(cardEl(container, "group:2"));
  await fireEvent.keyDown(window, { key: "Escape" });
  expect(onselect).toHaveBeenLastCalledWith(null);
  expect(onselect).toHaveBeenCalledTimes(5);

  // An Escape something else took does not deselect.
  await fireEvent.click(cardEl(container, "group:2"));
  expect(onselect).toHaveBeenCalledTimes(6);
  const taken = new KeyboardEvent("keydown", { key: "Escape", cancelable: true });
  taken.preventDefault();
  window.dispatchEvent(taken);
  expect(onselect).toHaveBeenCalledTimes(6);
});

test("add_card_ends_each_column", async () => {
  const onadd = vi.fn();
  const { container } = mount({ onadd });
  for (const section of container.querySelectorAll("section")) {
    expect(section.lastElementChild?.classList.contains("add")).toBe(true);
  }
  await fireEvent.click(screen.getByRole("button", { name: "+ группа" }));
  await fireEvent.click(screen.getByRole("button", { name: "+ Куда" }));
  await fireEvent.click(screen.getByRole("button", { name: "+ VPN" }));
  expect(onadd.mock.calls).toEqual([["group"], ["destination"], ["vpn"]]);
  // The old «+» in the headers is gone.
  expect(screen.queryByRole("button", { name: "Новая группа" })).toBeNull();
});

test("route_lines_on_cards_select_their_destination", async () => {
  // On narrow screens the arrows are hidden and these lines are the way to a destination.
  const onopen = vi.fn();
  const { container, onselect } = mount({ onopen });
  const card = container.querySelector<HTMLElement>('[data-key="group:1"]')!;
  await fireEvent.click(within(card).getByRole("button", { name: "Видео → Backup (выход выкл.)", hidden: true }));
  expect(onselect).toHaveBeenCalledWith({ kind: "card", key: "destination:3" });
  expect(onopen).not.toHaveBeenCalled();
});
