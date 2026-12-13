import { fireEvent, render, screen } from "@testing-library/svelte";
import { tick } from "svelte";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { model } from "../../tests/fixtures/model";
import { ApiError } from "../lib/server/api";
import { loadOrder, saveOrder } from "../lib/board/order";
import type { Selection } from "../lib/model/links";
import type { Model } from "../lib/server/types";
import { LinkDrag } from "../lib/board/linkdrag.svelte";
import MapView from "./Map.svelte";

// Cards laid out in three columns, 200×50 each, 70 px apart, in model order.
const COLUMN_X: Record<string, number> = { group: 0, destination: 300, exit: 600 };
const ORDER: Record<string, string[]> = {
  group: ["1", "2"],
  destination: ["1", "2", "3", "4", "5"],
  exit: ["wan1", "vpn1", "vpn2", "vpn3"],
};

function stubLayout() {
  vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(function (this: Element) {
    const key = (this as HTMLElement).dataset?.key;
    let [x, y, w, h] = [0, 0, 0, 0];
    if (key) {
      const [kind, id] = key.split(":");
      [x, y, w, h] = [COLUMN_X[kind], 40 + ORDER[kind].indexOf(id) * 70, 200, 50];
    }
    return { x, y, left: x, top: y, width: w, height: h, right: x + w, bottom: y + h, toJSON() {} } as DOMRect;
  });
}

beforeEach(() => {
  localStorage.clear();
  stubLayout();
});

afterEach(() => {
  vi.restoreAllMocks();
  localStorage.clear();
});

const at = (x: number, y: number) => ({ clientX: x, clientY: y, pointerId: 1, isPrimary: true, button: 0 });
const port = (c: HTMLElement, key: string) => c.querySelector<HTMLElement>(`[data-key="${key}"] .port`)!;
const targets = (c: HTMLElement) => [...c.querySelectorAll("[data-key].target")];
const keysOf = (c: HTMLElement, kind: string) =>
  [...c.querySelectorAll<HTMLElement>(`[data-key^="${kind}:"]`)].map((el) => el.dataset.key);

function fakeApi() {
  return { saveRouting: vi.fn(async (_id: number, _body: unknown) => {}) };
}

async function show(
  m: Model = model(),
  api = fakeApi(),
  onchanged = vi.fn(async () => true),
  selected: Selection | null = null,
  extra: Record<string, unknown> = {},
) {
  const onselect = vi.fn();
  const view = render(MapView, { model: m, selected, onselect, onopen: () => {}, api, onchanged, ...extra });
  await tick();
  return { ...view, api, onchanged, onselect };
}

test("drop_on_wrong_column_does_nothing", async () => {
  const { container, api } = await show();

  // A group's port over an exit card (two columns to the right).
  await fireEvent.pointerDown(port(container, "group:1"), at(200, 65));
  await fireEvent.pointerMove(document.body, at(650, 65));
  expect(targets(container)).toEqual([]);
  expect(container.querySelector("path.pending")).not.toBeNull();
  await fireEvent.pointerUp(document.body, at(650, 65));

  // A destination's port over a group card (to the left).
  await fireEvent.pointerDown(port(container, "destination:1"), at(500, 65));
  await fireEvent.pointerMove(document.body, at(50, 135));
  expect(targets(container)).toEqual([]);
  await fireEvent.pointerUp(document.body, at(50, 135));

  expect(api.saveRouting).not.toHaveBeenCalled();
  expect(container.querySelector("path.pending")).toBeNull();
  expect(screen.queryByRole("dialog")).toBeNull();
});

test("port_drop_saves_routing_at_once", async () => {
  const { container, api, onchanged } = await show();

  // Group 2 onto destination 5, which already has group 1.
  await fireEvent.pointerDown(port(container, "group:2"), at(200, 135));
  await fireEvent.pointerMove(document.body, at(350, 345));
  expect(targets(container).map((el) => (el as HTMLElement).dataset.key)).toEqual(["destination:5"]);
  await fireEvent.pointerUp(document.body, at(350, 345));
  expect(api.saveRouting).toHaveBeenCalledTimes(1);
  expect(api.saveRouting).toHaveBeenCalledWith(5, { groups: [1, 2], exits: ["wan1"], enabled: true, kill_switch: false });
  expect(targets(container)).toEqual([]);
  await vi.waitFor(() => expect(onchanged).toHaveBeenCalledTimes(1));
  // No form opens: the link is a draft already.
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(screen.queryByRole("complementary")).toBeNull();

  // A destination's port onto an exit puts the exit last.
  await fireEvent.pointerDown(port(container, "destination:1"), at(500, 65));
  await fireEvent.pointerMove(document.body, at(650, 205));
  await fireEvent.pointerUp(document.body, at(650, 205));
  expect(api.saveRouting).toHaveBeenLastCalledWith(1, {
    groups: [1],
    exits: ["vpn1", "vpn2"],
    enabled: true,
    kill_switch: false,
  });

  // Escape mid-drag cancels: the drop afterwards saves nothing.
  await fireEvent.pointerDown(port(container, "destination:1"), at(500, 65));
  await fireEvent.pointerMove(document.body, at(650, 205));
  expect(targets(container)).toHaveLength(1);
  await fireEvent.keyDown(window, { key: "Escape" });
  expect(targets(container)).toEqual([]);
  await fireEvent.pointerUp(document.body, at(650, 205));
  // A link that is already there saves nothing either.
  await fireEvent.pointerDown(port(container, "group:1"), at(200, 65));
  await fireEvent.pointerMove(document.body, at(350, 65));
  await fireEvent.pointerUp(document.body, at(350, 65));
  expect(api.saveRouting).toHaveBeenCalledTimes(2);
});

test("drop_on_a_destination_marked_for_deletion_does_nothing", async () => {
  const m = model();
  m.destinations[1].draft = "Delete";
  const { container, api } = await show(m);
  await fireEvent.pointerDown(port(container, "group:1"), at(200, 65));
  await fireEvent.pointerMove(document.body, at(350, 135));
  await fireEvent.pointerUp(document.body, at(350, 135));
  expect(api.saveRouting).not.toHaveBeenCalled();
});

test("a_server_refusal_shows_in_the_map_banner", async () => {
  const api = fakeApi();
  api.saveRouting.mockRejectedValueOnce(
    new ApiError(422, "Не удалось сохранить: WAN can only be the only exit", undefined, "other", "WAN can only be the only exit"),
  );
  const { container } = await show(model(), api);
  await fireEvent.pointerDown(port(container, "group:2"), at(200, 135));
  await fireEvent.pointerMove(document.body, at(350, 65));
  await fireEvent.pointerUp(document.body, at(350, 65));
  expect(api.saveRouting).toHaveBeenCalledTimes(1);
  const banner = await screen.findByRole("alert");
  expect(banner.textContent).toContain("WAN can only be the only exit");

  // The next action that works clears it.
  await fireEvent.pointerDown(port(container, "group:2"), at(200, 135));
  await fireEvent.pointerMove(document.body, at(350, 65));
  await fireEvent.pointerUp(document.body, at(350, 65));
  await vi.waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
});

test("draft_destination_arrow_is_marked", async () => {
  const m = model();
  // An applied destination with a pending change is marked too.
  m.destinations[1].draft = { Upsert: { ...m.destinations[1].applied!, kill_switch: false } };
  const { container } = await show(m);
  const line = (from: string, to: string) => container.querySelector(`path.line[data-from="${from}"][data-to="${to}"]`)!;
  const mark = (from: string, to: string) => container.querySelector(`path.mark[data-from="${from}"][data-to="${to}"]`);

  // Destination 5 is a draft never applied.
  expect(line("group:1", "destination:5").classList.contains("draft")).toBe(true);
  expect(mark("group:1", "destination:5")).not.toBeNull();
  expect(mark("destination:5", "exit:wan1")).not.toBeNull();
  expect(mark("group:2", "destination:2")).not.toBeNull();
  // Applied destinations without changes are not.
  expect(line("group:1", "destination:1").classList.contains("draft")).toBe(false);
  expect(mark("group:1", "destination:1")).toBeNull();
  expect(mark("destination:1", "exit:vpn1")).toBeNull();
});

const face = (c: HTMLElement, key: string) => c.querySelector<HTMLElement>(`[data-key="${key}"] .face`)!;
const IDLE = ["destination:1", "destination:2", "destination:3", "destination:4", "destination:5"];

test("card_drags_by_body_and_saves_order", async () => {
  const { container } = await show();
  const body = face(container, "destination:3");
  expect(container.querySelector(".slot")).toBeNull();

  await fireEvent.pointerDown(body, at(350, 185));
  await fireEvent.pointerMove(document.body, at(350, 155));
  // The card lifts; a slot of its height marks where it would land.
  expect(container.querySelector(".lifted")).not.toBeNull();
  expect(container.querySelector(".slot")).not.toBeNull();

  // Dropped over the second place.
  await fireEvent.pointerMove(document.body, at(350, 100));
  expect(keysOf(container, "destination")[1]).toBe("destination:3");
  await fireEvent.pointerUp(document.body, at(350, 100));
  const order = ["destination:1", "destination:3", "destination:2", "destination:4", "destination:5"];
  expect(keysOf(container, "destination")).toEqual(order);
  expect(loadOrder().where).toEqual(order);
  expect(container.querySelector(".slot")).toBeNull();
  expect(container.querySelector(".lifted")).toBeNull();
});

test("small_move_is_a_click", async () => {
  const { container, onselect } = await show();
  const body = face(container, "destination:3");
  await fireEvent.pointerDown(body, at(350, 185));
  await fireEvent.pointerMove(document.body, at(353, 185));
  expect(container.querySelector(".slot")).toBeNull();
  await fireEvent.pointerUp(document.body, at(353, 185));
  await fireEvent.click(body);
  expect(onselect).toHaveBeenCalledWith({ kind: "card", key: "destination:3" });
  expect(keysOf(container, "destination")).toEqual(IDLE);
  expect(loadOrder().where).toEqual([]);
});

test("the_click_that_ends_a_drag_selects_nothing", async () => {
  const { container, onselect } = await show();
  await fireEvent.pointerDown(face(container, "destination:3"), at(350, 185));
  await fireEvent.pointerMove(document.body, at(350, 100));
  expect(container.querySelector(".lifted")).not.toBeNull();
  await fireEvent.pointerUp(document.body, at(350, 100));
  // The face was swapped for a slot and back: click the one on the page now.
  await fireEvent.click(face(container, "destination:3"));
  await fireEvent.click(container.querySelector(".board")!);
  expect(onselect).not.toHaveBeenCalled();
});

test("card_drag_cancel_restores_order", async () => {
  const { container } = await show();

  // Escape puts the card back.
  await fireEvent.pointerDown(face(container, "destination:3"), at(350, 185));
  await fireEvent.pointerMove(document.body, at(350, 50));
  expect(container.querySelector(".lifted")).not.toBeNull();
  expect(keysOf(container, "destination")[0]).toBe("destination:3");
  await fireEvent.keyDown(window, { key: "Escape" });
  expect(keysOf(container, "destination")).toEqual(IDLE);
  expect(container.querySelector(".slot")).toBeNull();
  await fireEvent.pointerUp(document.body, at(350, 50));
  expect(keysOf(container, "destination")).toEqual(IDLE);

  // Released outside its column: the same.
  await fireEvent.pointerDown(face(container, "destination:3"), at(350, 185));
  await fireEvent.pointerMove(document.body, at(350, 50));
  expect(container.querySelector(".lifted")).not.toBeNull();
  expect(keysOf(container, "destination")[0]).toBe("destination:3");
  await fireEvent.pointerMove(document.body, at(650, 50));
  expect(container.querySelector(".lifted")).not.toBeNull();
  expect(keysOf(container, "destination")).toEqual(IDLE);
  await fireEvent.pointerUp(document.body, at(650, 50));
  expect(keysOf(container, "destination")).toEqual(IDLE);
  expect(container.querySelector(".slot")).toBeNull();

  expect(loadOrder().where).toEqual([]);
  expect(localStorage.length).toBe(0);
});

test("escape_mid_drag_does_not_deselect", async () => {
  const { container, onselect } = await show(model(), fakeApi(), undefined, { kind: "card", key: "destination:3" });
  await fireEvent.pointerDown(face(container, "destination:3"), at(350, 185));
  await fireEvent.pointerMove(document.body, at(350, 50));
  await fireEvent.keyDown(window, { key: "Escape" });
  expect(onselect).not.toHaveBeenCalled();
  await fireEvent.keyDown(window, { key: "Escape" });
  expect(onselect).toHaveBeenCalledWith(null);
});

test("pointercancel_ends_a_card_drag", async () => {
  const { container } = await show();
  await fireEvent.pointerDown(face(container, "destination:3"), at(350, 185));
  await fireEvent.pointerMove(document.body, at(350, 100));
  expect(container.querySelector(".lifted")).not.toBeNull();
  await fireEvent(document.body, Object.assign(new Event("pointercancel", { bubbles: true }), { pointerId: 1 }));
  expect(container.querySelector(".lifted")).toBeNull();
  expect(container.querySelector(".slot")).toBeNull();
  await fireEvent.pointerUp(document.body, at(350, 100));
  expect(keysOf(container, "destination")).toEqual(IDLE);
  expect(localStorage.length).toBe(0);
});

test("the_port_does_not_drag_the_card", async () => {
  const { container } = await show();
  await fireEvent.pointerDown(port(container, "destination:3"), at(500, 205));
  await fireEvent.pointerMove(document.body, at(500, 100));
  expect(container.querySelector(".slot")).toBeNull();
  expect(container.querySelector("path.pending")).not.toBeNull();
});

test("reset_icon_only_for_a_reordered_column", async () => {
  saveOrder({ who: ["group:2", "group:1"], where: ["destination:2", "destination:1"], via: [] });
  const { container } = await show();
  const resets = () => screen.queryAllByRole("button", { name: "Сбросить порядок колонки" });
  expect(resets()).toHaveLength(2);

  await fireEvent.click(resets()[0]);
  expect(keysOf(container, "group")).toEqual(["group:1", "group:2"]);
  expect(loadOrder()).toEqual({ who: [], where: ["destination:2", "destination:1"], via: [] });
  expect(keysOf(container, "destination").slice(0, 2)).toEqual(["destination:2", "destination:1"]);
  expect(resets()).toHaveLength(1);

  await fireEvent.click(resets()[0]);
  expect(loadOrder()).toEqual({ who: [], where: [], via: [] });
  expect(resets()).toHaveLength(0);
});

test("alt_arrows_move_the_selected_card", async () => {
  const { container } = await show(model(), fakeApi(), undefined, { kind: "card", key: "group:1" });
  await fireEvent.keyDown(window, { key: "ArrowDown" });
  expect(keysOf(container, "group")).toEqual(["group:1", "group:2"]);

  await fireEvent.keyDown(window, { key: "ArrowDown", altKey: true });
  expect(keysOf(container, "group")).toEqual(["group:2", "group:1"]);
  expect(loadOrder().who).toEqual(["group:2", "group:1"]);
  await fireEvent.keyDown(window, { key: "ArrowDown", altKey: true });
  expect(keysOf(container, "group")).toEqual(["group:2", "group:1"]);
  await fireEvent.keyDown(window, { key: "ArrowUp", altKey: true });
  expect(keysOf(container, "group")).toEqual(["group:1", "group:2"]);
});


test("other_pointers_do_not_move_or_end_a_drag", async () => {
  const { container, api } = await show();
  await fireEvent.pointerDown(port(container, "group:1"), at(200, 65));
  await fireEvent.pointerMove(document.body, { ...at(350, 135), pointerId: 2 });
  expect(targets(container)).toEqual([]);
  await fireEvent.pointerUp(document.body, { ...at(350, 135), pointerId: 2 });
  expect(container.querySelector("path.pending")).not.toBeNull();
  await fireEvent.pointerMove(document.body, at(350, 135));
  await fireEvent.pointerUp(document.body, at(350, 135));
  expect(api.saveRouting).toHaveBeenCalledTimes(1);
});

test("leaving_the_window_cancels_a_drag", async () => {
  const { container, api } = await show();
  await fireEvent.pointerDown(port(container, "group:1"), at(200, 65));
  await fireEvent.pointerMove(document.body, at(350, 135));
  await fireEvent.blur(window);
  expect(container.querySelector("path.pending")).toBeNull();
  await fireEvent.pointerUp(document.body, at(350, 135));
  expect(api.saveRouting).not.toHaveBeenCalled();

  await fireEvent.pointerDown(port(container, "group:1"), at(200, 65));
  await fireEvent.pointerMove(document.body, at(350, 135));
  Object.defineProperty(document, "visibilityState", { value: "hidden", configurable: true });
  await fireEvent(document, new Event("visibilitychange"));
  Object.defineProperty(document, "visibilityState", { value: "visible", configurable: true });
  expect(container.querySelector("path.pending")).toBeNull();
  await fireEvent.pointerUp(document.body, at(350, 135));
  expect(api.saveRouting).not.toHaveBeenCalled();
});

test("arrows_are_measured_again_after_the_flip", async () => {
  vi.useFakeTimers();
  try {
    let shift = 0;
    vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(function (this: Element) {
      const key = (this as HTMLElement).dataset?.key;
      let [x, y, w, h] = [0, 0, 0, 0];
      if (key) {
        const [kind, id] = key.split(":");
        [x, y, w, h] = [COLUMN_X[kind], 40 + ORDER[kind].indexOf(id) * 70 + (key === "destination:1" ? shift : 0), 200, 50];
      }
      return { x, y, left: x, top: y, width: w, height: h, right: x + w, bottom: y + h, toJSON() {} } as DOMRect;
    });
    const { container } = await show();
    const path = () => container.querySelector('path.line[data-from="group:1"][data-to="destination:1"]')!.getAttribute("d");
    const before = path();
    // The card lands elsewhere once the animation is over.
    shift = 30;
    await vi.advanceTimersByTimeAsync(100);
    expect(path()).toBe(before);
    await vi.advanceTimersByTimeAsync(100);
    expect(path()).not.toBe(before);
  } finally {
    vi.useRealTimers();
  }
});

/** What a real click is: the press, the release, then the click. */
async function press(el: Element, x: number, y: number) {
  await fireEvent.pointerDown(el, at(x, y));
  await fireEvent.pointerUp(el, at(x, y));
  await fireEvent.click(el);
}
const ok = (c: HTMLElement) => [...c.querySelectorAll<HTMLElement>("[data-key].target-ok")].map((el) => el.dataset.key);
const wording = {
  wan: "WAN нельзя добавить к «Куда», у которого уже есть выход",
  busy: "Подождите: предыдущее изменение ещё сохраняется",
};
/** The routing model with a third VPN and destination 1 on two exits. */
function twoExits() {
  const m = model();
  m.exits.push({ ...m.exits[2], id: "vpn3", name: "Third" });
  m.destinations[0].applied!.exits = ["vpn1", "vpn2"];
  return m;
}
const grab = (c: HTMLElement, from: string, to: string) =>
  c.querySelector<SVGElement>(`.link[data-from="${from}"][data-to="${to}"] .grab`)!;
const trash = (c: HTMLElement, from: string, to: string) =>
  c.querySelector<SVGElement>(`.trash[data-from="${from}"][data-to="${to}"]`)!;

test("port_drag_to_a_card_saves_the_link", async () => {
  const { container, api } = await show();
  await fireEvent.pointerDown(port(container, "group:2"), at(200, 135));
  await fireEvent.pointerMove(document.body, at(350, 135));
  // Suitable cards of the next column are lit: those without group 2, and no other column.
  expect(ok(container)).toEqual(["destination:1", "destination:3", "destination:5"]);
  expect(targets(container)).toEqual([]);
  await fireEvent.pointerMove(document.body, at(350, 205));
  expect(targets(container).map((el) => (el as HTMLElement).dataset.key)).toEqual(["destination:3"]);
  await fireEvent.pointerUp(document.body, at(350, 205));
  expect(api.saveRouting).toHaveBeenCalledTimes(1);
  expect(api.saveRouting).toHaveBeenCalledWith(3, { groups: [1, 2], exits: ["vpn2"], enabled: true, kill_switch: false });
  expect(ok(container)).toEqual([]);
});

test("port_click_then_card_click_saves_the_link", async () => {
  const { container, api, onselect } = await show();
  await fireEvent.pointerDown(port(container, "group:2"), at(200, 135));
  await fireEvent.pointerUp(document.body, at(200, 135));
  await fireEvent.click(port(container, "group:2"));
  // Still following the pointer, with the suitable cards lit.
  expect(container.querySelector("path.pending")).not.toBeNull();
  expect(ok(container)).toEqual(["destination:1", "destination:3", "destination:5"]);
  await fireEvent.pointerMove(document.body, at(350, 205));
  expect(container.querySelector("path.pending")).not.toBeNull();
  expect(api.saveRouting).not.toHaveBeenCalled();

  await press(face(container, "destination:3"), 350, 205);
  expect(api.saveRouting).toHaveBeenCalledTimes(1);
  expect(api.saveRouting).toHaveBeenCalledWith(3, { groups: [1, 2], exits: ["vpn2"], enabled: true, kill_switch: false });
  expect(container.querySelector("path.pending")).toBeNull();
  expect(container.querySelector(".lifted")).toBeNull();
  // The click that saved the link selects nothing.
  expect(onselect).not.toHaveBeenCalled();
});

test("escape_or_miss_cancels_a_new_link", async () => {
  const { container, api, onselect } = await show();
  const follow = async () => {
    await fireEvent.pointerDown(port(container, "group:2"), at(200, 135));
    await fireEvent.pointerUp(document.body, at(200, 135));
    expect(container.querySelector("path.pending")).not.toBeNull();
  };
  await follow();
  await fireEvent.keyDown(window, { key: "Escape" });
  expect(container.querySelector("path.pending")).toBeNull();

  await follow();
  await press(container.querySelector<HTMLElement>(".board")!, 900, 500);
  expect(container.querySelector("path.pending")).toBeNull();
  // A card of another column is a miss too.
  await follow();
  await press(face(container, "exit:vpn1"), 700, 135);
  expect(container.querySelector("path.pending")).toBeNull();
  expect(api.saveRouting).not.toHaveBeenCalled();
  expect(onselect).not.toHaveBeenCalled();
});

test("forbidden_link_shows_a_hint_and_sends_nothing", async () => {
  const { container, api } = await show();
  // WAN as the second exit of destination 1.
  await fireEvent.pointerDown(port(container, "destination:1"), at(500, 65));
  await fireEvent.pointerMove(document.body, at(650, 65));
  expect(ok(container)).toEqual(["exit:vpn2"]);
  expect(targets(container)).toEqual([]);
  expect(screen.getByRole("alert").textContent).toContain(wording.wan);
  await fireEvent.pointerUp(document.body, at(650, 65));
  expect(api.saveRouting).not.toHaveBeenCalled();
  expect(container.querySelector("path.pending")).toBeNull();
  expect(screen.getByRole("alert").textContent).toContain(wording.wan);

  // A click on a refused card says why as well.
  await fireEvent.pointerDown(port(container, "destination:1"), at(500, 65));
  await fireEvent.pointerUp(document.body, at(500, 65));
  expect(screen.queryByRole("alert")).toBeNull();
  await press(face(container, "exit:wan1"), 700, 65);
  expect(screen.getByRole("alert").textContent).toContain(wording.wan);
  expect(api.saveRouting).not.toHaveBeenCalled();
  expect(container.querySelector("path.pending")).toBeNull();

  // The × closes the hint at once.
  await fireEvent.click(screen.getByRole("button", { name: "Закрыть подсказку" }));
  expect(screen.queryByRole("alert")).toBeNull();
});

test("hover_trash_removes_the_link", async () => {
  const { container, api, onchanged } = await show();
  const can = trash(container, "group:1", "destination:1");
  expect(can.getAttribute("aria-label")).toBe("Удалить связь «Телефоны» → «Офис»");
  await fireEvent.click(can);
  expect(api.saveRouting).toHaveBeenCalledWith(1, { groups: [], exits: ["vpn1"], enabled: true, kill_switch: false });
  await vi.waitFor(() => expect(onchanged).toHaveBeenCalledTimes(1));
  // It takes no selection with it.
  expect(screen.queryByRole("dialog")).toBeNull();
});

test("removed_link_hides_before_the_save_resolves", async () => {
  let settle!: () => void;
  const api = { saveRouting: vi.fn(() => new Promise<void>((res) => (settle = res))) };
  const { container } = await show(model(), api);

  await fireEvent.click(trash(container, "group:1", "destination:1"));
  await tick();
  // The line is gone while the save is still in flight.
  expect(container.querySelector(".link[data-from='group:1'][data-to='destination:1']")).toBeNull();
  // Another link is untouched.
  expect(container.querySelector(".link[data-from='group:2'][data-to='destination:2']")).not.toBeNull();

  settle();
  // The save went through and the model was read again: the key is dropped (the static fixture still has the link).
  await vi.waitFor(() => expect(container.querySelector(".link[data-from='group:1'][data-to='destination:1']")).not.toBeNull());
});

test("failed_remove_brings_the_link_back_with_an_error", async () => {
  let reject!: (e: unknown) => void;
  const api = { saveRouting: vi.fn(() => new Promise<void>((_res, rej) => (reject = rej))) };
  const { container } = await show(model(), api);

  await fireEvent.click(trash(container, "group:1", "destination:1"));
  await tick();
  // The line is gone while the save is still in flight.
  expect(container.querySelector(".link[data-from='group:1'][data-to='destination:1']")).toBeNull();

  reject(new ApiError(500, "boom"));
  await vi.waitFor(() => expect(screen.getByRole("alert")).not.toBeNull());
  // The save failed: the line is drawn again, and the error is said.
  expect(container.querySelector(".link[data-from='group:1'][data-to='destination:1']")).not.toBeNull();
});

test("refused_remove_leaves_the_link_drawn", async () => {
  let settle!: () => void;
  const api = { saveRouting: vi.fn(() => new Promise<void>((res) => (settle = res))) };
  const { container } = await show(model(), api);

  // The first removal holds the lock; the second one is refused as busy.
  await fireEvent.click(trash(container, "group:1", "destination:1"));
  await fireEvent.click(trash(container, "group:2", "destination:2"));
  await tick();
  expect(container.querySelector(".link[data-from='group:2'][data-to='destination:2']")).not.toBeNull();
  expect(screen.getByRole("alert").textContent).toContain(wording.busy);

  settle();
  // The first removal completes; the second one was never hidden.
  await vi.waitFor(() => expect(container.querySelector(".link[data-from='group:1'][data-to='destination:1']")).not.toBeNull());
  expect(container.querySelector(".link[data-from='group:2'][data-to='destination:2']")).not.toBeNull();
});

test("grabbed_exit_end_moves_to_another_exit", async () => {
  const { container, api } = await show(twoExits());
  await fireEvent.pointerDown(grab(container, "destination:1", "exit:vpn1"), at(600, 135));
  await fireEvent.pointerMove(document.body, at(700, 275));
  // Only the exit end can be grabbed; another exit lights up, the one already used does not.
  expect(ok(container)).toContain("exit:vpn3");
  expect(ok(container)).not.toContain("exit:vpn2");
  expect(container.querySelector("path.pending")).not.toBeNull();
  await fireEvent.pointerUp(document.body, at(700, 275));
  expect(api.saveRouting).toHaveBeenCalledTimes(1);
  expect(api.saveRouting).toHaveBeenCalledWith(1, { groups: [1], exits: ["vpn3", "vpn2"], enabled: true, kill_switch: false });
  // There is no handle on the destination end.
  expect(container.querySelectorAll(".link[data-from='group:1'][data-to='destination:1'] .grab")).toHaveLength(1);
  expect(container.querySelector(".link[data-from='destination:1'][data-to='exit:vpn1'] .grab")).not.toBeNull();
});

test("grabbed_group_end_moves_to_another_group", async () => {
  const { container, api } = await show();
  await fireEvent.pointerDown(grab(container, "group:1", "destination:1"), at(212, 65));
  await fireEvent.pointerMove(document.body, at(100, 135));
  await fireEvent.pointerUp(document.body, at(100, 135));
  expect(api.saveRouting).toHaveBeenCalledTimes(1);
  expect(api.saveRouting).toHaveBeenCalledWith(1, { groups: [2], exits: ["vpn1"], enabled: true, kill_switch: false });
});

test("grabbed_end_dropped_nowhere_changes_nothing", async () => {
  const { container, api } = await show(twoExits());
  await fireEvent.pointerDown(grab(container, "destination:1", "exit:vpn1"), at(600, 135));
  await fireEvent.pointerMove(document.body, at(900, 500));
  await fireEvent.pointerUp(document.body, at(900, 500));
  expect(api.saveRouting).not.toHaveBeenCalled();
  expect(container.querySelector("path.pending")).toBeNull();
  // Dropped back on its own place: still nothing to save.
  await fireEvent.pointerDown(grab(container, "destination:1", "exit:vpn1"), at(600, 135));
  await fireEvent.pointerMove(document.body, at(700, 135));
  await fireEvent.pointerUp(document.body, at(700, 135));
  expect(api.saveRouting).not.toHaveBeenCalled();
});

test("second_link_action_while_saving_is_refused_visibly", async () => {
  const api = fakeApi();
  let finish = () => {};
  api.saveRouting.mockImplementationOnce(() => new Promise<void>((resolve) => (finish = resolve)));
  const { container, onchanged } = await show(model(), api);

  await fireEvent.pointerDown(port(container, "group:2"), at(200, 135));
  await fireEvent.pointerMove(document.body, at(350, 65));
  await fireEvent.pointerUp(document.body, at(350, 65));
  expect(api.saveRouting).toHaveBeenCalledTimes(1);
  expect(screen.queryByRole("alert")).toBeNull();

  // A drag, a trash and a grab are all refused with a hint; nothing is sent.
  await fireEvent.pointerDown(port(container, "group:2"), at(200, 135));
  expect(screen.getByRole("alert").textContent).toContain(wording.busy);
  expect(container.querySelector("path.pending")).toBeNull();
  await fireEvent.click(trash(container, "group:1", "destination:3"));
  await fireEvent.pointerDown(grab(container, "group:1", "destination:3"), at(212, 65));
  expect(api.saveRouting).toHaveBeenCalledTimes(1);
  expect(screen.getByRole("alert").textContent).toContain(wording.busy);

  // The first save is not disturbed, and the map takes actions again after it.
  finish();
  await vi.waitFor(() => expect(onchanged).toHaveBeenCalledTimes(1));
  await fireEvent.click(trash(container, "group:1", "destination:3"));
  expect(api.saveRouting).toHaveBeenCalledTimes(2);
});

test("hint_closes_after_5_s", async () => {
  vi.useFakeTimers();
  try {
    const { container } = await show();
    const refuse = async () => {
      await fireEvent.pointerDown(port(container, "destination:1"), at(500, 65));
      await fireEvent.pointerMove(document.body, at(650, 65));
      await fireEvent.pointerUp(document.body, at(650, 65));
    };
    await refuse();
    expect(screen.queryByRole("alert")).not.toBeNull();
    await vi.advanceTimersByTimeAsync(4900);
    expect(screen.queryByRole("alert")).not.toBeNull();
    await vi.advanceTimersByTimeAsync(200);
    expect(screen.queryByRole("alert")).toBeNull();

    // A newer hint gets its own five seconds.
    await refuse();
    await vi.advanceTimersByTimeAsync(3000);
    await refuse();
    await vi.advanceTimersByTimeAsync(3000);
    expect(screen.queryByRole("alert")).not.toBeNull();
    await vi.advanceTimersByTimeAsync(2100);
    expect(screen.queryByRole("alert")).toBeNull();
  } finally {
    vi.useRealTimers();
  }
});

test("a_hidden_trash_does_nothing_on_touch", async () => {
  vi.stubGlobal("matchMedia", (q: string) => ({ matches: q === "(hover: none)" }));
  try {
    const { container, api, rerender } = await show();
    await fireEvent.click(trash(container, "group:1", "destination:1"));
    await fireEvent.pointerDown(grab(container, "group:1", "destination:1"), at(212, 65));
    expect(api.saveRouting).not.toHaveBeenCalled();
    expect(container.querySelector("path.pending")).toBeNull();
    // Selected, it works.
    await rerender({ selected: { kind: "link", link: { destination: 1, group: 1 } } });
    await fireEvent.click(trash(container, "group:1", "destination:1"));
    expect(api.saveRouting).toHaveBeenCalledTimes(1);
  } finally {
    vi.unstubAllGlobals();
  }
});

const touch = (x: number, y: number) => ({ ...at(x, y), pointerType: "touch" });
const lifted = (c: HTMLElement) => c.querySelector(".lifted");

test("touch_drag_needs_long_press", async () => {
  vi.useFakeTimers();
  try {
    const { container } = await show();
    // A swipe at once is a scroll, not a drag.
    await fireEvent.pointerDown(face(container, "destination:3"), touch(350, 185));
    await vi.advanceTimersByTimeAsync(100);
    await fireEvent.pointerMove(document.body, touch(350, 165));
    expect(lifted(container)).toBeNull();
    await fireEvent.pointerMove(document.body, touch(350, 100));
    expect(lifted(container)).toBeNull();
    await fireEvent.pointerUp(document.body, touch(350, 100));
    expect(keysOf(container, "destination")).toEqual(IDLE);

    // Held for 300 ms, it lifts.
    await fireEvent.pointerDown(face(container, "destination:3"), touch(350, 185));
    await vi.advanceTimersByTimeAsync(300);
    await fireEvent.pointerMove(document.body, touch(350, 165));
    expect(lifted(container)).not.toBeNull();
    await fireEvent.pointerUp(document.body, touch(350, 165));
  } finally {
    vi.useRealTimers();
  }
});

test("touch_small_wobble_then_hold_lifts", async () => {
  vi.useFakeTimers();
  try {
    const { container } = await show();
    await fireEvent.pointerDown(face(container, "destination:3"), touch(350, 185));
    await fireEvent.pointerMove(document.body, touch(350, 180));
    await vi.advanceTimersByTimeAsync(300);
    await fireEvent.pointerMove(document.body, touch(350, 160));
    expect(lifted(container)).not.toBeNull();
    await fireEvent.pointerUp(document.body, touch(350, 160));
  } finally {
    vi.useRealTimers();
  }
});

test("touchmove_listener_is_added_with_the_press_and_blocks_only_once_armed", async () => {
  vi.useFakeTimers();
  const add = vi.spyOn(window, "addEventListener");
  const remove = vi.spyOn(window, "removeEventListener");
  const blockers = () => add.mock.calls.filter(([type]) => type === "touchmove");
  try {
    const { container } = await show();
    await fireEvent.pointerDown(face(container, "destination:3"), touch(350, 185));
    expect(blockers()).toHaveLength(1);
    const [, handler, options] = blockers()[0];
    expect(options).toEqual({ passive: false });
    const early = new Event("touchmove", { cancelable: true });
    window.dispatchEvent(early);
    expect(early.defaultPrevented).toBe(false);
    await vi.advanceTimersByTimeAsync(300);
    const move = new Event("touchmove", { cancelable: true });
    window.dispatchEvent(move);
    expect(move.defaultPrevented).toBe(true);
    await fireEvent.pointerUp(document.body, touch(350, 185));
    expect(remove).toHaveBeenCalledWith("touchmove", handler);
    const later = new Event("touchmove", { cancelable: true });
    window.dispatchEvent(later);
    expect(later.defaultPrevented).toBe(false);
  } finally {
    vi.useRealTimers();
  }
});

test("a_touch_released_before_the_long_press_never_arms", async () => {
  vi.useFakeTimers();
  try {
    const { container } = await show();
    await fireEvent.pointerDown(face(container, "destination:3"), touch(350, 185));
    await fireEvent.pointerUp(document.body, touch(350, 185));
    await vi.advanceTimersByTimeAsync(500);
    const later = new Event("touchmove", { cancelable: true });
    window.dispatchEvent(later);
    expect(later.defaultPrevented).toBe(false);
  } finally {
    vi.useRealTimers();
  }
});

test("poll_mid_drag_cancels", async () => {
  // jsdom has no Web Animations, which the cards' flip asks for when one is removed.
  Object.defineProperty(Element.prototype, "getAnimations", { value: () => [], configurable: true });
  try {
    const { container, rerender } = await show();
    await fireEvent.pointerDown(face(container, "destination:3"), at(350, 185));
    await fireEvent.pointerMove(document.body, at(350, 100));
    expect(lifted(container)).not.toBeNull();
    // A poll took a neighbour away.
    const m = model();
    m.destinations = m.destinations.filter((d) => d.applied?.id !== 4);
    await rerender({ model: m });
    await tick();
    expect(lifted(container)).toBeNull();
    expect(container.querySelector(".slot")).toBeNull();
    await fireEvent.pointerUp(document.body, at(350, 100));
    expect(keysOf(container, "destination")).toEqual(["destination:1", "destination:2", "destination:3", "destination:5"]);
    expect(loadOrder().where).toEqual([]);
    expect(localStorage.length).toBe(0);
  } finally {
    Reflect.deleteProperty(Element.prototype, "getAnimations");
  }
});

test("a_poll_that_changes_nothing_keeps_the_drag", async () => {
  const { container, rerender } = await show();
  await fireEvent.pointerDown(face(container, "destination:3"), at(350, 185));
  await fireEvent.pointerMove(document.body, at(350, 100));
  await rerender({ model: model() });
  await tick();
  expect(lifted(container)).not.toBeNull();
});

test("focus_returns_after_drop", async () => {
  const { container } = await show();
  await fireEvent.pointerDown(face(container, "destination:3"), at(350, 185));
  await fireEvent.pointerMove(document.body, at(350, 100));
  await fireEvent.pointerUp(document.body, at(350, 100));
  await tick();
  expect(document.activeElement).toBe(face(container, "destination:3"));
});

test("focus_stays_put_when_the_order_did_not_change", async () => {
  const { container } = await show();
  await fireEvent.pointerDown(face(container, "destination:3"), at(350, 185));
  await fireEvent.pointerMove(document.body, at(350, 165));
  await fireEvent.pointerUp(document.body, at(350, 185));
  await tick();
  expect(document.activeElement).not.toBe(face(container, "destination:3"));
});

test("ghost_is_inert", async () => {
  const { container } = await show();
  await fireEvent.pointerDown(face(container, "destination:3"), at(350, 185));
  await fireEvent.pointerMove(document.body, at(350, 100));
  const ghost = lifted(container)!;
  expect(ghost.getAttribute("aria-hidden")).toBe("true");
  expect(ghost.hasAttribute("inert")).toBe(true);
});

test("blur_cancels_drag", async () => {
  const { container } = await show();
  await fireEvent.pointerDown(face(container, "destination:3"), at(350, 185));
  await fireEvent.pointerMove(document.body, at(350, 100));
  await fireEvent.blur(window);
  expect(lifted(container)).toBeNull();
  await fireEvent.pointerUp(document.body, at(350, 100));
  expect(loadOrder().where).toEqual([]);
});

test("hidden_tab_cancels_drag", async () => {
  const { container } = await show();
  await fireEvent.pointerDown(face(container, "destination:3"), at(350, 185));
  await fireEvent.pointerMove(document.body, at(350, 100));
  Object.defineProperty(document, "visibilityState", { value: "hidden", configurable: true });
  try {
    await fireEvent(document, new Event("visibilitychange"));
  } finally {
    Object.defineProperty(document, "visibilityState", { value: "visible", configurable: true });
  }
  expect(lifted(container)).toBeNull();
  await fireEvent.pointerUp(document.body, at(350, 100));
  expect(loadOrder().where).toEqual([]);
});

test("alt_arrows_in_input_do_nothing", async () => {
  const { container } = await show(model(), fakeApi(), undefined, { kind: "card", key: "group:1" });
  const input = document.body.appendChild(document.createElement("input"));
  try {
    await fireEvent.keyDown(input, { key: "ArrowDown", altKey: true });
    expect(keysOf(container, "group")).toEqual(["group:1", "group:2"]);
    expect(loadOrder().who).toEqual([]);
  } finally {
    input.remove();
  }
});

test("step_during_drag_ignored", async () => {
  const { container } = await show(model(), fakeApi(), undefined, { kind: "card", key: "group:1" });
  await fireEvent.pointerDown(face(container, "destination:3"), at(350, 185));
  await fireEvent.pointerMove(document.body, at(350, 100));
  await fireEvent.keyDown(window, { key: "ArrowDown", altKey: true });
  expect(keysOf(container, "group")).toEqual(["group:1", "group:2"]);
  await fireEvent.pointerUp(document.body, at(350, 100));
  expect(loadOrder().who).toEqual([]);
});

test("link_and_card_drags_exclude_each_other", async () => {
  const { container } = await show();
  await fireEvent.pointerDown(face(container, "destination:3"), at(350, 185));
  await fireEvent.pointerMove(document.body, at(350, 100));
  expect(lifted(container)).not.toBeNull();
  await fireEvent.pointerDown(port(container, "group:1"), at(200, 65));
  expect(lifted(container)).toBeNull();
  expect(container.querySelector("path.pending")).not.toBeNull();

  await fireEvent.pointerDown(face(container, "destination:3"), at(350, 185));
  expect(container.querySelector("path.pending")).toBeNull();
  await fireEvent.pointerMove(document.body, at(350, 100));
  expect(lifted(container)).not.toBeNull();
});

test("port_press_while_following_keeps_link", async () => {
  const { container, api } = await show();
  await fireEvent.pointerDown(port(container, "group:2"), at(200, 135));
  await fireEvent.pointerUp(document.body, at(200, 135));
  expect(container.querySelector("path.pending")).not.toBeNull();
  // Another port pressed: the same link goes on.
  await fireEvent.pointerDown(port(container, "group:1"), at(200, 65));
  await fireEvent.pointerUp(document.body, at(200, 65));
  expect(container.querySelector("path.pending")).not.toBeNull();
  await press(face(container, "destination:1"), 350, 65);
  expect(api.saveRouting).toHaveBeenCalledTimes(1);
  expect(api.saveRouting).toHaveBeenCalledWith(1, expect.objectContaining({ groups: [1, 2] }));
});

test("hint_after_destroy_sets_no_timer", async () => {
  vi.useFakeTimers();
  try {
    const api = fakeApi();
    let fail = (_e: unknown) => {};
    api.saveRouting.mockImplementationOnce(() => new Promise<void>((_, reject) => (fail = reject)));
    const { container, unmount } = await show(model(), api);
    await fireEvent.pointerDown(port(container, "group:2"), at(200, 135));
    await fireEvent.pointerMove(document.body, at(350, 65));
    await fireEvent.pointerUp(document.body, at(350, 65));
    expect(api.saveRouting).toHaveBeenCalledTimes(1);
    unmount();
    await vi.advanceTimersByTimeAsync(1000);
    expect(vi.getTimerCount()).toBe(0);
    fail(new Error("boom"));
    await vi.advanceTimersByTimeAsync(0);
    expect(vi.getTimerCount()).toBe(0);
  } finally {
    vi.useRealTimers();
  }
});

test("refused_release_says_why_again", async () => {
  vi.useFakeTimers();
  try {
    const { container } = await show();
    await fireEvent.pointerDown(port(container, "destination:1"), at(500, 65));
    await fireEvent.pointerMove(document.body, at(650, 65));
    expect(screen.getByRole("alert").textContent).toContain(wording.wan);
    await vi.advanceTimersByTimeAsync(6000);
    expect(screen.queryByRole("alert")).toBeNull();
    // Still over the refused card: letting go says why once more.
    await fireEvent.pointerUp(document.body, at(650, 65));
    expect(screen.getByRole("alert").textContent).toContain(wording.wan);
  } finally {
    vi.useRealTimers();
  }
});

test("busy_hint_once", async () => {
  const api = fakeApi();
  let finish = () => {};
  api.saveRouting.mockImplementationOnce(() => new Promise<void>((resolve) => (finish = resolve)));
  const { container, onchanged } = await show(model(), api);
  await fireEvent.pointerDown(port(container, "group:2"), at(200, 135));
  await fireEvent.pointerMove(document.body, at(350, 65));
  await fireEvent.pointerUp(document.body, at(350, 65));
  const say = vi.spyOn(LinkDrag.prototype, "say");
  await fireEvent.pointerDown(port(container, "group:2"), at(200, 135));
  expect(say).toHaveBeenCalledTimes(1);
  say.mockClear();
  await fireEvent.click(trash(container, "group:1", "destination:3"));
  expect(say).toHaveBeenCalledTimes(1);
  // The save is let go: the lock is shared by every test.
  finish();
  await vi.waitFor(() => expect(onchanged).toHaveBeenCalledTimes(1));
});

test("board_is_dragging_for_a_link_only_past_the_slop_or_while_following", async () => {
  const { container } = await show();
  const board = container.querySelector(".board")!;
  await fireEvent.pointerDown(port(container, "group:2"), at(200, 135));
  expect(board.classList.contains("dragging")).toBe(false);
  await fireEvent.pointerMove(document.body, at(202, 135));
  expect(board.classList.contains("dragging")).toBe(false);
  await fireEvent.pointerMove(document.body, at(260, 135));
  expect(board.classList.contains("dragging")).toBe(true);
  await fireEvent.pointerMove(document.body, at(200, 135));
  await fireEvent.pointerUp(document.body, at(200, 135));
  // A clicked port is followed: the line is in the hand.
  expect(board.classList.contains("dragging")).toBe(true);
});

test("trash_shows_on_keyboard_focus", async () => {
  const { container } = await show();
  const hit = container.querySelector<SVGElement>('.link[data-from="group:1"][data-to="destination:1"] .hit')!;
  const shown = (el: Element) => el.classList.contains("shown");
  expect(shown(trash(container, "group:1", "destination:1"))).toBe(false);
  hit.focus();
  await tick();
  expect(shown(trash(container, "group:1", "destination:1"))).toBe(true);
  expect(shown(grab(container, "group:1", "destination:1"))).toBe(true);
  hit.blur();
  await tick();
  expect(shown(trash(container, "group:1", "destination:1"))).toBe(false);
});

test("hovering_a_link_shows_its_trash_alone_even_beside_the_selected_one", async () => {
  const { container } = await show(model(), fakeApi(), vi.fn(async () => true), { kind: "link", link: { destination: 1, group: 1 } });
  const shown = (el: Element) => el.classList.contains("shown");
  const selected = trash(container, "group:1", "destination:1");
  const other = trash(container, "group:1", "destination:3");
  expect(shown(selected)).toBe(true);
  const link = container.querySelector('.link[data-from="group:1"][data-to="destination:3"]')!;
  await fireEvent.pointerEnter(link, { pointerType: "mouse" });
  expect(shown(other)).toBe(true);
  expect(shown(selected)).toBe(false);
  await fireEvent.pointerLeave(link, { pointerType: "mouse" });
  expect(shown(selected)).toBe(true);
  expect(shown(other)).toBe(false);
});

test("pointing_at_a_trash_singles_out_the_link_it_removes", async () => {
  const { container } = await show();
  const line = (from: string, to: string) =>
    container.querySelector(`.link[data-from="${from}"][data-to="${to}"] .line`)!;
  const halo = () => container.querySelectorAll(".halo");
  const can = trash(container, "group:1", "destination:1");
  // Trashes lie above all the lines, so no neighbour's line can cover one.
  expect(can.closest(".link")).toBeNull();
  await fireEvent.pointerEnter(can, { pointerType: "mouse" });
  expect(halo()).toHaveLength(1);
  expect(halo()[0].closest(".link")!.getAttribute("data-to")).toBe("destination:1");
  expect(line("group:1", "destination:1").classList.contains("dim")).toBe(false);
  expect(line("group:1", "destination:3").classList.contains("dim")).toBe(true);
  await fireEvent.pointerLeave(can, { pointerType: "mouse" });
  expect(halo()).toHaveLength(0);
  expect(line("group:1", "destination:3").classList.contains("dim")).toBe(false);
});

test("a_removed_link_leaves_no_link_singled_out", async () => {
  const { container } = await show();
  const line = container.querySelector('.link[data-from="group:1"][data-to="destination:3"] .line')!;
  const can = trash(container, "group:1", "destination:1");
  await fireEvent.pointerEnter(can, { pointerType: "mouse" });
  expect(line.classList.contains("dim")).toBe(true);
  // The trash goes with its link, without a pointerleave.
  await fireEvent.click(can);
  await tick();
  expect(line.classList.contains("dim")).toBe(false);
});

test("touch_does_not_hover_a_link", async () => {
  const { container } = await show();
  const link = container.querySelector('.link[data-from="group:1"][data-to="destination:3"]')!;
  await fireEvent.pointerEnter(link, { pointerType: "touch" });
  expect(trash(container, "group:1", "destination:3").classList.contains("shown")).toBe(false);
});

test("unmounting_mid_long_press_leaves_no_timer", async () => {
  vi.useFakeTimers();
  try {
    const { container, unmount } = await show();
    await vi.advanceTimersByTimeAsync(1000);
    await fireEvent.pointerDown(face(container, "destination:3"), touch(350, 185));
    unmount();
    await vi.advanceTimersByTimeAsync(0);
    expect(vi.getTimerCount()).toBe(0);
  } finally {
    vi.useRealTimers();
  }
});

test("unmounting_an_armed_touch_drag_removes_the_touchmove_block", async () => {
  vi.useFakeTimers();
  try {
    const { container, unmount } = await show();
    await fireEvent.pointerDown(face(container, "destination:3"), touch(350, 185));
    await vi.advanceTimersByTimeAsync(300);
    const blocked = new Event("touchmove", { cancelable: true });
    window.dispatchEvent(blocked);
    expect(blocked.defaultPrevented).toBe(true);
    unmount();
    const free = new Event("touchmove", { cancelable: true });
    window.dispatchEvent(free);
    expect(free.defaultPrevented).toBe(false);
  } finally {
    vi.useRealTimers();
  }
});

test("a_drop_then_unmount_moves_no_focus", async () => {
  const { container, unmount } = await show();
  const before = document.activeElement;
  await fireEvent.pointerDown(face(container, "destination:3"), at(350, 185));
  await fireEvent.pointerMove(document.body, at(350, 100));
  await fireEvent.pointerUp(document.body, at(350, 100));
  unmount();
  await tick();
  expect(document.activeElement).toBe(before);
});

test("map_link_edit_refused_while_panel_dirty", async () => {
  // The drawer edits destination 1 with unsaved changes: its links are not edited from the map (S6).
  const { container, api } = await show(model(), fakeApi(), undefined, null, { editing: "destination:1" });
  await fireEvent.click(trash(container, "group:1", "destination:1"));
  expect(api.saveRouting).not.toHaveBeenCalled();
  expect((await screen.findByRole("alert")).textContent).toContain("Сначала сохраните или отмените правки в панели");
  // Another destination is not held by it.
  await fireEvent.click(trash(container, "group:1", "destination:3"));
  expect(api.saveRouting).toHaveBeenCalledTimes(1);
});
