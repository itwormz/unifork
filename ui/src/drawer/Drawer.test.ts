import { fireEvent, render, screen, within } from "@testing-library/svelte";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { model as fixture } from "../../tests/fixtures/model";
import { tick } from "svelte";
import App from "../App.svelte";
import Confirm from "../components/Confirm.svelte";
import { guard } from "../lib/shell/guard.svelte";
import { toast } from "../lib/shell/toast.svelte";
import { routingLock } from "../lib/model/savelock.svelte";
import { usedBy } from "../lib/model/usage";
import type { EventView, ExitIpInfo, Model, Preview } from "../lib/server/types";
import source from "../App.svelte?raw";

let current: Model;
let events: EventView[];
type Fetch = (path: string, init?: RequestInit) => Promise<Response>;
let seenFetch: ReturnType<typeof vi.fn<Fetch>>;

const seen: ExitIpInfo = {
  ip: "203.0.113.50",
  country: "Netherlands",
  country_iso: "NL",
  city: "Amsterdam",
  asn_org: "Example Hosting",
  checked_at: 1_700_000_000,
};
const event = (id: number, text: string): EventView => ({ id, at: 1_700_000_000 - id, level: "info", kind: "x", object: "destination:1", params: {}, text });
const preview = (): Preview => ({ entries: [], dropped: [], errors: [], over_limit: false });

beforeEach(() => {
  // jsdom has no Web Animations: the cards' `animate:flip` needs it once the model changes.
  Element.prototype.getAnimations = () => [];
  vi.useFakeTimers();
  vi.setSystemTime(1_000_000);
  history.replaceState(null, "", "#/map");
  current = fixture();
  events = [];
  seenFetch = vi.fn<Fetch>(async (path, init) => {
    if (path === "/api/v2/session") return new Response(JSON.stringify({ user: "admin" }));
    if (path === "/api/v2/plan") return new Response(JSON.stringify({ items: [] }));
    if (path.startsWith("/api/v2/events")) return new Response(JSON.stringify({ events }));
    if (path.endsWith("/versions")) return new Response("[]");
    if (path.endsWith("/ip-check") && init?.method === "POST") return new Response(JSON.stringify(seen));
    if (path === "/api/v2/destinations/preview") return new Response(JSON.stringify(preview()));
    return new Response(JSON.stringify(current));
  });
  vi.stubGlobal("fetch", seenFetch);
});
afterEach(() => {
  vi.restoreAllMocks();
  guard.dirty = false;
  routingLock.busy = false;
  routingLock.stale = false;
  vi.useRealTimers();
  vi.unstubAllGlobals();
  history.replaceState(null, "", location.pathname);
});

async function mount() {
  const view = render(App);
  await vi.advanceTimersByTimeAsync(0);
  return view;
}
const face = (container: HTMLElement, key: string) => container.querySelector<HTMLButtonElement>(`[data-key="${key}"] > button.face`)!;
const drawer = () => screen.getByRole("complementary");
const tab = (name: string) => within(drawer()).getByRole("tab", { name });

/** The drawer is drawn until its slot has shrunk (200 ms at most). */
const closed = async () => {
  await vi.advanceTimersByTimeAsync(300);
  expect(screen.queryByRole("complementary")).toBeNull();
};

test("card_click_opens_overview", async () => {
  const { container } = await mount();
  expect(screen.queryByRole("complementary")).toBeNull();
  await fireEvent.click(face(container, "destination:1"));
  const d = screen.getByRole("complementary", { name: "Офис" });
  expect(tab("Обзор").getAttribute("aria-selected")).toBe("true");
  expect(within(d).getByText("Куда · IP и подсети")).toBeTruthy();
  expect(face(container, "destination:1").getAttribute("aria-pressed")).toBe("true");
  // The tab is tied to its panel.
  const panel = within(d).getByRole("tabpanel");
  expect(tab("Обзор").getAttribute("aria-controls")).toBe(panel.id);
  expect(panel.getAttribute("aria-labelledby")).toBe(tab("Обзор").id);
  // Another card switches the drawer to it.
  await fireEvent.click(face(container, "group:1"));
  expect(screen.getAllByRole("complementary")).toHaveLength(1);
  expect(screen.getByRole("complementary", { name: "Телефоны" })).toBeTruthy();
});

test("double_click_opens_settings_tab", async () => {
  const { container } = await mount();
  const card = face(container, "group:1");
  await fireEvent.click(card);
  await fireEvent.dblClick(card);
  expect(tab("Настройки").getAttribute("aria-selected")).toBe("true");
  expect(within(drawer()).getByRole("textbox", { name: "Имя" })).toBeTruthy();
});

test("changes_opened_from_settings_keep_their_footer", async () => {
  current.pending = 1;
  const { container } = await mount();
  const card = face(container, "group:1");
  await fireEvent.click(card);
  await fireEvent.dblClick(card);
  expect(within(drawer()).getByRole("button", { name: "Сохранить" })).toBeTruthy();
  // The settings' footer goes away after the changes' footer came: it must not take that one along.
  await fireEvent.click(screen.getByRole("button", { name: /^Применить · / }));
  await vi.advanceTimersByTimeAsync(300);
  const changes = screen.getByRole("complementary", { name: "Очередь применения" });
  expect(within(changes).getByRole("button", { name: "Применить" })).toBeTruthy();
  expect(within(changes).queryByRole("button", { name: "Сохранить" })).toBeNull();
});

test("link_click_opens_destination_with_link_highlighted", async () => {
  Object.assign(current.destinations[0].applied!, { groups: [1, 2], exits: ["vpn1", "vpn2"] });
  vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(function (this: Element) {
    const key = (this as HTMLElement).dataset?.key;
    const rows: Record<string, number> = { "group:1": 0, "group:2": 1, "destination:1": 0, "exit:vpn1": 0, "exit:vpn2": 1 };
    const x = key?.startsWith("group") ? 0 : key?.startsWith("destination") ? 300 : 600;
    const y = key ? 40 + (rows[key] ?? 2) * 70 : 0;
    const [w, h] = key ? [200, 50] : [0, 0];
    return { x, y, left: x, top: y, width: w, height: h, right: x + w, bottom: y + h, toJSON() {} } as DOMRect;
  });
  const { container } = await mount();
  await vi.advanceTimersByTimeAsync(200);
  await fireEvent.click(container.querySelector('path.hit[data-from="destination:1"][data-to="exit:vpn2"]')!);
  const d = screen.getByRole("complementary", { name: "Офис" });
  const lit = Array.from(d.querySelectorAll(".name.highlight"));
  expect(lit.map((e) => e.textContent?.trim())).toEqual(["Backup"]);
  expect(tab("Обзор").getAttribute("aria-selected")).toBe("true");
});

test("overview_has_no_free_text_inputs", async () => {
  const { container } = await mount();
  for (const key of ["destination:1", "destination:3", "group:1", "exit:vpn1", "exit:wan1"]) {
    await fireEvent.click(face(container, key));
    const d = drawer();
    // A destination's Overview edits its links with selects and buttons; nothing else is typed into.
    expect(d.querySelectorAll("input, textarea")).toHaveLength(0);
    if (key !== "destination:1" && key !== "destination:3") expect(d.querySelectorAll("select")).toHaveLength(0);
    // The checks stay buttons.
    if (key === "exit:vpn1") expect(within(d).getByRole("button", { name: "Проверить внешний IP" })).toBeTruthy();
    if (key === "destination:3") expect(within(d).getByRole("button", { name: "Проверить" })).toBeTruthy();
  }
});

test("used_by_rows_open_that_object", async () => {
  const { container } = await mount();
  await fireEvent.click(face(container, "exit:vpn1"));
  const rows = within(drawer()).getAllByRole("button", { name: /^(Офис|Сайты)$/ });
  expect(rows.map((r) => r.textContent)).toEqual(["Офис", "Сайты"]);
  await fireEvent.click(rows[1]);
  expect(screen.getByRole("complementary", { name: "Сайты" })).toBeTruthy();
  expect(tab("Обзор").getAttribute("aria-selected")).toBe("true");
  // A group lists its destinations too.
  await fireEvent.click(face(container, "group:1"));
  expect(within(drawer()).getByRole("button", { name: "Офис" })).toBeTruthy();
  expect(usedBy(current, "group:1")).toEqual(["destination:1", "destination:3", "destination:5"]);
  expect(usedBy(current, "exit:wan1")).toEqual(["destination:4", "destination:5"]);
  expect(usedBy(current, "router")).toEqual([]);
});

test("journal_tab_shows_object_events", async () => {
  events = [event(2, "Правило записано"), event(1, "Черновик сохранён")];
  const { container } = await mount();
  await fireEvent.click(face(container, "destination:1"));
  await fireEvent.click(tab("Журнал"));
  await vi.advanceTimersByTimeAsync(0);
  expect(screen.getByText("Правило записано")).toBeTruthy();
  const asked = seenFetch.mock.calls.map(([p]) => String(p)).filter((p) => p.startsWith("/api/v2/events"));
  expect(asked.at(-1)).toContain("destination%3A1");
});

test("drawer_object_gone", async () => {
  const { container } = await mount();
  await fireEvent.click(face(container, "destination:1"));
  expect(screen.getByRole("complementary", { name: "Офис" })).toBeTruthy();
  current = fixture();
  current.destinations = current.destinations.slice(1);
  await vi.advanceTimersByTimeAsync(60000);
  const d = screen.getByRole("complementary", { name: "Объект удалён" });
  expect(within(d).getByRole("heading", { name: "Объект удалён" })).toBeTruthy();
  const buttons = within(d).getAllByRole("button", { name: "Закрыть" });
  expect(buttons).toHaveLength(2);
  await fireEvent.click(buttons[1]);
  await closed();
});

test("long_name_is_truncated_with_title", async () => {
  const long = "Очень длинное имя ".repeat(5).slice(0, 80);
  current.destinations[0].applied!.name = long;
  current.groups[0].applied!.name = long;
  const { container } = await mount();
  await fireEvent.click(face(container, "destination:1"));
  const heading = within(drawer()).getByRole("heading", { level: 2 });
  expect(heading.getAttribute("title")).toBe(long);
  // The usage rows of a group carry the full name in `title` as well.
  await fireEvent.click(face(container, "exit:vpn1"));
  const row = within(drawer()).getAllByRole("button").find((b) => b.getAttribute("title") === long)!;
  expect(row.textContent).toBe(long);
  await fireEvent.click(face(container, "group:1"));
  expect(within(drawer()).getByRole("heading", { level: 2 }).getAttribute("title")).toBe(long);
  // Truncation is the component's CSS: jsdom applies none, so it is read from the sources.
  const css = (await import("../ui/Drawer.svelte?raw")).default;
  expect(css).toMatch(/h2,\s*\.subtitle \{[^}]*text-overflow: ellipsis/);
  expect((await import("../ui/KeyValue.svelte?raw")).default).toMatch(/\.value \{[^}]*text-overflow: ellipsis/);
});

test("keyboard_opens_tabs_and_closes_drawer", async () => {
  const { container } = await mount();
  // Enter on a focused card is a click on its button.
  await fireEvent.click(face(container, "group:1"));
  const overview = tab("Обзор");
  await fireEvent.keyDown(overview, { key: "ArrowRight" });
  expect(tab("Настройки").getAttribute("aria-selected")).toBe("true");
  await fireEvent.keyDown(tab("Настройки"), { key: "ArrowRight" });
  expect(tab("Журнал").getAttribute("aria-selected")).toBe("true");
  await fireEvent.keyDown(window, { key: "Escape" });
  await closed();
  expect(face(container, "group:1").getAttribute("aria-pressed")).toBe("false");
});

test("unsaved_edits_are_asked_about_before_leaving", async () => {
  const { container } = await mount();
  await fireEvent.click(face(container, "group:1"));
  guard.dirty = true;
  // Tab, other card and Escape each ask; "stay" changes nothing.
  for (const act of [
    () => fireEvent.click(tab("Журнал")),
    () => fireEvent.click(face(container, "group:2")),
    () => fireEvent.keyDown(window, { key: "Escape" }),
  ]) {
    await act();
    const dialog = await screen.findByRole("dialog", { name: "Отменить изменения?" });
    await fireEvent.click(within(dialog).getByRole("button", { name: "Остаться" }));
    await vi.advanceTimersByTimeAsync(0);
    expect(screen.getByRole("complementary", { name: "Телефоны" })).toBeTruthy();
    expect(tab("Обзор").getAttribute("aria-selected")).toBe("true");
  }
  await fireEvent.click(tab("Журнал"));
  await fireEvent.click(await within(await screen.findByRole("dialog")).findByRole("button", { name: "Отменить изменения" }));
  await vi.advanceTimersByTimeAsync(0);
  expect(tab("Журнал").getAttribute("aria-selected")).toBe("true");
  expect(guard.dirty).toBe(false);
});

test("map_not_covered_when_drawer_open", async () => {
  const { container } = await mount();
  const slot = container.querySelector<HTMLElement>(".slot")!;
  expect(slot.classList.contains("open")).toBe(false);
  await fireEvent.click(face(container, "group:1"));
  // The screen column gives up the drawer's width: the slot is a sibling in the row, not an overlay.
  expect(slot.classList.contains("open")).toBe(true);
  expect(slot.parentElement).toBe(container.querySelector(".shell"));
  expect(source).toMatch(/\.slot\.open \{[^}]*width: 380px/);
  expect(source).toMatch(/\.slot \{[^}]*transition: width 150ms/);
  // After the move the map measures its links again.
  const resized = vi.fn();
  window.addEventListener("resize", resized);
  await fireEvent(slot, Object.assign(new Event("transitionend", { bubbles: true }), { propertyName: "width" }));
  expect(resized).toHaveBeenCalled();
  window.removeEventListener("resize", resized);
});

// Ported from the bottom panel.

test("exit_overview_shows_server_ip_check_and_destinations", async () => {
  current.exits[1].server = "198.51.100.7";
  current.exits[1].ip_info = seen;
  const { container } = await mount();
  await fireEvent.click(face(container, "exit:vpn1"));
  expect(screen.getByRole("complementary", { name: "Рабочий" })).toBeTruthy();
  expect(screen.getByText("198.51.100.7")).toBeTruthy();
  const block = screen.getByTestId("public-ip");
  expect(block.textContent).toContain("203.0.113.50");
  expect(block.textContent).toContain("Amsterdam");
  await fireEvent.click(screen.getByRole("button", { name: "Проверить внешний IP" }));
  await vi.advanceTimersByTimeAsync(0);
  expect(seenFetch.mock.calls.some(([p]) => String(p).endsWith("/ip-check"))).toBe(true);
});

test("an_ip_check_holds_the_drawer", async () => {
  let finish!: () => void;
  const base = seenFetch.getMockImplementation()!;
  seenFetch.mockImplementation(async (path: string, init?: RequestInit) =>
    String(path).endsWith("/ip-check")
      ? new Promise<Response>((r) => (finish = () => r(new Response(JSON.stringify({ ip: "203.0.113.9" })))))
      : base(path, init),
  );
  const { container } = await mount();
  await fireEvent.click(face(container, "exit:vpn1"));
  await fireEvent.click(screen.getByRole("button", { name: "Проверить внешний IP" }));
  // The check runs: another card does not replace the drawer.
  await fireEvent.click(face(container, "group:1"));
  expect(screen.getByRole("complementary", { name: "Рабочий" })).toBeTruthy();
  finish();
  await vi.advanceTimersByTimeAsync(0);
  await fireEvent.click(face(container, "group:1"));
  expect(screen.getByRole("complementary", { name: "Телефоны" })).toBeTruthy();
});

test("link_overview_shows_status_and_order", async () => {
  Object.assign(current.destinations[0].applied!, { exits: ["vpn1", "vpn2"] });
  const { container } = await mount();
  await fireEvent.click(face(container, "destination:1"));
  const d = drawer();
  expect(within(within(d).getByRole("list", { name: "Через что, по порядку" })).getByText("1")).toBeTruthy();
  expect(within(within(d).getByRole("list", { name: "Через что, по порядку" })).getByText("2")).toBeTruthy();
  expect(within(d).getByText("Рабочий · сейчас")).toBeTruthy();
  expect(within(d).getByText("Переключение: первый живой по порядку")).toBeTruthy();
});

test("draft_and_read_only_markers_shown", async () => {
  current.destinations[1].applied!.read_only = "rule-7";
  const { container } = await mount();
  await fireEvent.click(face(container, "destination:5"));
  expect(within(drawer()).getByText("изменено, ждёт применения")).toBeTruthy();
  expect(within(drawer()).getByText("Куда · Весь трафик · черновик")).toBeTruthy();
  await fireEvent.click(face(container, "destination:2"));
  expect(screen.getByText(/UniFork его не меняет/)).toBeTruthy();
});

const net = (addr: string) => ({
  value: { Net: { addr, prefix: 32 } },
  origin: { Domain: "video.example.com" },
  comment: "",
  first_seen: 0,
  last_confirmed: 0,
  watch_domain: null,
});

test("dns_now_compares_with_the_rule_and_resets_with_the_object", async () => {
  current.destinations[2].applied_addresses = [net("203.0.113.1"), net("203.0.113.2"), net("203.0.113.3")];
  const { container } = await mount();
  const answer = (entries: unknown[]) => {
    const base = seenFetch.getMockImplementation()!;
    seenFetch.mockImplementation(async (path: string, init?: RequestInit) =>
      path === "/api/v2/destinations/preview" ? new Response(JSON.stringify({ ...preview(), entries })) : base(path, init),
    );
  };
  await fireEvent.click(face(container, "destination:3"));
  answer([net("203.0.113.1"), net("203.0.113.4")]);
  await fireEvent.click(screen.getByRole("button", { name: "Проверить" }));
  await vi.advanceTimersByTimeAsync(0);
  expect(screen.getByText("новые адреса: 1 · пропали: 2")).toBeTruthy();
  await fireEvent.click(face(container, "destination:2"));
  expect(screen.queryByRole("button", { name: "Проверить" })).toBeNull();
  await fireEvent.click(face(container, "destination:3"));
  expect(screen.queryByText("новые адреса: 1 · пропали: 2")).toBeNull();
});

// Fix round 1: unsaved edits of the editors in the drawer.

/** Opens group 1 on Settings and types into its name: the editor is dirty. */
async function dirtySettings() {
  const view = await mount();
  const card = face(view.container, "group:1");
  await fireEvent.click(card);
  await fireEvent.dblClick(card);
  await fireEvent.input(within(drawer()).getByRole("textbox", { name: "Имя" }), { target: { value: "Другое" } });
  await vi.advanceTimersByTimeAsync(0);
  expect(guard.dirty).toBe(true);
  return view;
}
const stay = async () => {
  const dialog = await screen.findByRole("dialog", { name: "Отменить изменения?" });
  await fireEvent.click(within(dialog).getByRole("button", { name: "Остаться" }));
  await vi.advanceTimersByTimeAsync(0);
};
const discard = async () => {
  const dialog = await screen.findByRole("dialog", { name: "Отменить изменения?" });
  await fireEvent.click(within(dialog).getByRole("button", { name: "Отменить изменения" }));
  await vi.advanceTimersByTimeAsync(0);
};

test("empty_board_click_with_dirty_settings_asks", async () => {
  const { container } = await dirtySettings();
  const board = container.querySelector<HTMLElement>(".board")!;
  await fireEvent.click(board);
  await stay();
  expect(screen.getByRole("complementary", { name: "Телефоны" })).toBeTruthy();
  expect(face(container, "group:1").getAttribute("aria-pressed")).toBe("true");
  await fireEvent.click(board);
  await discard();
  await closed();
  expect(face(container, "group:1").getAttribute("aria-pressed")).toBe("false");
});

test("selecting_another_card_with_dirty_settings_asks", async () => {
  const { container } = await dirtySettings();
  await fireEvent.click(face(container, "group:2"));
  await stay();
  expect(screen.getByRole("complementary", { name: "Телефоны" })).toBeTruthy();
  await fireEvent.click(face(container, "group:2"));
  await discard();
  expect(screen.getByRole("complementary", { name: "Все устройства" })).toBeTruthy();
  expect(guard.dirty).toBe(false);
});

test("closing_drawer_with_dirty_settings_asks", async () => {
  await dirtySettings();
  await fireEvent.click(within(drawer()).getByRole("button", { name: "Закрыть" }));
  await stay();
  expect(screen.getByRole("complementary", { name: "Телефоны" })).toBeTruthy();
  await fireEvent.keyDown(window, { key: "Escape" });
  await discard();
  await closed();
});

test("the_editors_clear_the_mark_when_they_go", async () => {
  const { container } = await dirtySettings();
  await fireEvent.click(tab("Обзор"));
  await discard();
  expect(guard.dirty).toBe(false);
  await fireEvent.click(face(container, "exit:vpn1"));
  await fireEvent.dblClick(face(container, "exit:vpn1"));
  await fireEvent.input(within(drawer()).getByRole("textbox"), { target: { value: "Метка" } });
  expect(guard.dirty).toBe(true);
  await fireEvent.click(face(container, "destination:1"));
  await discard();
  await fireEvent.dblClick(face(container, "destination:1"));
  await fireEvent.input(within(drawer()).getByRole("textbox", { name: "Имя" }), { target: { value: "Офис 2" } });
  expect(guard.dirty).toBe(true);
});

test("the_slot_reacts_only_to_its_own_width_transition", async () => {
  const { container } = await mount();
  const slot = container.querySelector<HTMLElement>(".slot")!;
  const resized = vi.fn();
  window.addEventListener("resize", resized);
  await fireEvent(slot, Object.assign(new Event("transitionend", { bubbles: true }), { propertyName: "opacity" }));
  await fireEvent(slot.appendChild(document.createElement("i")), Object.assign(new Event("transitionend", { bubbles: true }), { propertyName: "width" }));
  expect(resized).not.toHaveBeenCalled();
  await fireEvent(slot, Object.assign(new Event("transitionend", { bubbles: true }), { propertyName: "width" }));
  expect(resized).toHaveBeenCalledTimes(1);
  window.removeEventListener("resize", resized);
});

test("kill_switch_label_is_a_dictionary_text", async () => {
  const { container } = await mount();
  await fireEvent.click(face(container, "destination:1"));
  expect(within(drawer()).getByText("Kill Switch")).toBeTruthy();
  expect((await import("./DestinationOverview.svelte?raw")).default).not.toMatch(/label="Kill Switch"/);
});

test("group_rows_have_a_label_and_one_list_row", async () => {
  Object.assign(current.destinations[0].applied!, { groups: [1, 2] });
  const { container } = await mount();
  await fireEvent.click(face(container, "destination:1"));
  const rows = Array.from(drawer().querySelectorAll(".kv")).filter((r) => r.querySelector(".label")?.textContent === "");
  expect(rows).toHaveLength(0);
});

test("focus_moves_into_the_drawer_and_returns_to_the_card", async () => {
  const { container } = await mount();
  const card = face(container, "group:1");
  card.focus();
  await fireEvent.click(card);
  await vi.advanceTimersByTimeAsync(0);
  expect(drawer().contains(document.activeElement)).toBe(true);
  await fireEvent.keyDown(window, { key: "Escape" });
  await vi.advanceTimersByTimeAsync(0);
  expect(document.activeElement).toBe(face(container, "group:1"));
});

test("a_refused_tab_change_puts_focus_back_on_the_selected_tab", async () => {
  await dirtySettings();
  const settings = tab("Настройки");
  settings.focus();
  await fireEvent.keyDown(settings, { key: "ArrowRight" });
  await stay();
  expect(document.activeElement).toBe(tab("Настройки"));
});

test("a_link_that_is_gone_is_dropped_from_the_drawer", async () => {
  Object.assign(current.destinations[0].applied!, { groups: [1, 2], exits: ["vpn1", "vpn2"] });
  vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(function (this: Element) {
    const key = (this as HTMLElement).dataset?.key;
    const x = key?.startsWith("group") ? 0 : key?.startsWith("destination") ? 300 : 600;
    const [w, h] = key ? [200, 50] : [0, 0];
    return { x, y: 0, left: x, top: 0, width: w, height: h, right: x + w, bottom: h, toJSON() {} } as DOMRect;
  });
  const { container } = await mount();
  await vi.advanceTimersByTimeAsync(200);
  await fireEvent.click(container.querySelector('path.hit[data-from="destination:1"][data-to="exit:vpn2"]')!);
  expect(drawer().querySelectorAll(".name.highlight")).toHaveLength(1);
  current = fixture();
  Object.assign(current.destinations[0].applied!, { groups: [1, 2], exits: ["vpn1"] });
  await vi.advanceTimersByTimeAsync(60000);
  expect(drawer().querySelectorAll(".value.highlight")).toHaveLength(0);
  expect(container.querySelector(".card.selected")?.getAttribute("data-key")).toBe("destination:1");
});

test("the_covered_screen_is_inert_while_a_narrow_drawer_is_open", async () => {
  vi.stubGlobal("innerWidth", 600);
  const { container } = await mount();
  expect((container.querySelector(".column") as HTMLElement).inert).toBe(false);
  await fireEvent.click(face(container, "group:1"));
  expect((container.querySelector(".column") as HTMLElement).inert).toBe(true);
  // The rail is not on a narrow page: it opens from the menu button, which is in the covered column.
  expect(container.querySelector(".rail")).toBeNull();
  await fireEvent.keyDown(window, { key: "Escape" });
  expect((container.querySelector(".column") as HTMLElement).inert).toBe(false);
});

test("a_narrow_drawer_lies_in_the_top_layer_and_a_wide_one_in_the_page", async () => {
  vi.stubGlobal("innerWidth", 600);
  const { container } = await mount();
  const slot = container.querySelector<HTMLElement>(".slot")!;
  expect(slot.hasAttribute("popover")).toBe(false);
  await fireEvent.click(face(container, "group:1"));
  // Over the page without a z-index.
  expect(slot.getAttribute("popover")).toBe("manual");
  expect(slot.dataset.shown).toBe("");
  expect(container.querySelector(".slot")).toBe(slot);
  // A toast shows in it, above it, not under it on the covered page.
  const dismiss = toast("Готово");
  try {
    await tick();
    expect(slot.contains(screen.getByText("Готово"))).toBe(true);
  } finally {
    dismiss();
  }
  await fireEvent.keyDown(window, { key: "Escape" });
  expect(slot.hasAttribute("popover")).toBe(false);
  // A wide screen keeps the drawer in the page, beside the map.
  vi.stubGlobal("innerWidth", 1200);
  window.dispatchEvent(new Event("resize"));
  await fireEvent.click(face(container, "group:1"));
  expect(slot.hasAttribute("popover")).toBe(false);
});

test("a_screen_turned_across_900_px_keeps_the_drawer_and_its_toasts_follow", async () => {
  vi.stubGlobal("innerWidth", 600);
  const { container } = await mount();
  const slot = container.querySelector<HTMLElement>(".slot")!;
  const region = () => within(slot).getByRole("status", { hidden: true });
  await fireEvent.click(face(container, "group:1"));
  expect(region().dataset.shown).toBe("");
  // Closed, its toast region closes too, to open above the drawer the next time.
  await fireEvent.keyDown(window, { key: "Escape" });
  expect(region().dataset.shown).toBeUndefined();
  await fireEvent.click(face(container, "group:1"));
  expect(region().dataset.shown).toBe("");
  const aside = slot.querySelector("aside");
  // Turned wide, the drawer is the same element, in the page, and toasts go back to the page.
  vi.stubGlobal("innerWidth", 1200);
  window.dispatchEvent(new Event("resize"));
  await tick();
  expect(slot.querySelector("aside")).toBe(aside);
  expect(slot.hasAttribute("popover")).toBe(false);
  const dismiss = toast("Готово");
  try {
    await tick();
    expect(slot.contains(screen.getByText("Готово"))).toBe(false);
  } finally {
    dismiss();
  }
  vi.stubGlobal("innerWidth", 600);
  window.dispatchEvent(new Event("resize"));
  await tick();
  expect(slot.querySelector("aside")).toBe(aside);
  expect(slot.getAttribute("popover")).toBe("manual");
});

test("a_screen_turned_narrow_under_a_confirm_keeps_the_confirm_on_top", async () => {
  const { container } = await mount();
  const slot = container.querySelector<HTMLElement>(".slot")!;
  await fireEvent.click(face(container, "group:1"));
  const confirm = render(Confirm, { title: "Удалить?", lines: [], confirmLabel: "Удалить", onconfirm: vi.fn(), oncancel: vi.fn() });
  vi.stubGlobal("innerWidth", 600);
  window.dispatchEvent(new Event("resize"));
  await tick();
  // The drawer waits in the page: risen now, it would cover the dialog that was opened before it.
  expect(slot.hasAttribute("popover")).toBe(false);
  confirm.unmount();
  await tick();
  expect(slot.getAttribute("popover")).toBe("manual");
  expect(slot.dataset.shown).toBe("");
});

test("a_screen_turned_narrow_under_the_drawers_own_confirm_keeps_it_on_screen", async () => {
  const { container } = await mount();
  const slot = container.querySelector<HTMLElement>(".slot")!;
  await fireEvent.click(face(container, "group:1"));
  await fireEvent.click(tab("Настройки"));
  await fireEvent.click(within(drawer()).getByRole("button", { name: "Удалить" }));
  const dialog = screen.getByRole("dialog");
  expect(slot.contains(dialog)).toBe(true);
  vi.stubGlobal("innerWidth", 600);
  window.dispatchEvent(new Event("resize"));
  await tick();
  // A closed popover is not drawn, and neither is a dialog inside it: the page would stay inert with nothing to press.
  expect(getComputedStyle(slot).display).not.toBe("none");
  await fireEvent.click(within(dialog).getByRole("button", { name: "Отмена" }));
  await tick();
  expect(slot.getAttribute("popover")).toBe("manual");
  expect(slot.dataset.shown).toBe("");
});


test("apply_opens_changes_drawer_without_tabs", async () => {
  await mount();
  await fireEvent.click(screen.getByRole("button", { name: "Применить · 2" }));
  await vi.advanceTimersByTimeAsync(0);
  expect(drawer().getAttribute("aria-label")).toBe("Очередь применения");
  expect(within(drawer()).queryByRole("tablist")).toBeNull();
  // The apply button is in the drawer's footer, below the scrolling body.
  expect(within(drawer().querySelector("footer")!).getByRole("button", { name: "Применить" })).toBeTruthy();
});

test("vpn_import_in_drawer_without_tabs", async () => {
  await mount();
  await fireEvent.click(screen.getByRole("button", { name: "+ VPN" }));
  expect(drawer().getAttribute("aria-label")).toBe("Новый VPN");
  expect(within(drawer()).queryByRole("tablist")).toBeNull();
  expect(within(drawer()).getByLabelText("Имя")).toBeTruthy();
  expect(within(drawer().querySelector("footer")!).getByRole("button", { name: "Создать" })).toBeTruthy();
});

test("drawer_keeps_its_content_until_the_slot_has_shrunk", async () => {
  const { container } = await mount();
  const slot = container.querySelector<HTMLElement>(".slot")!;
  const end = (name: string) => fireEvent(slot, Object.assign(new Event("transitionend", { bubbles: true }), { propertyName: name }));

  await fireEvent.click(face(container, "exit:vpn1"));
  await fireEvent.keyDown(window, { key: "Escape" });
  // Closing: the slot shrinks over the drawer, which does not vanish before it is done.
  expect(slot.classList.contains("open")).toBe(false);
  expect(screen.getByRole("complementary")).toBeTruthy();
  // Another property's end does not count.
  await end("opacity");
  expect(screen.getByRole("complementary")).toBeTruthy();
  await end("width");
  expect(screen.queryByRole("complementary")).toBeNull();

  // Without a transition event (a reduced-motion browser) 200 ms are enough.
  await fireEvent.click(face(container, "exit:vpn1"));
  await fireEvent.keyDown(window, { key: "Escape" });
  await vi.advanceTimersByTimeAsync(150);
  expect(screen.getByRole("complementary")).toBeTruthy();
  await vi.advanceTimersByTimeAsync(60);
  expect(screen.queryByRole("complementary")).toBeNull();

  // Opened again while it was closing: the new content stays.
  await fireEvent.click(face(container, "exit:vpn1"));
  await fireEvent.keyDown(window, { key: "Escape" });
  await fireEvent.click(face(container, "destination:1"));
  await vi.advanceTimersByTimeAsync(300);
  expect(screen.getByRole("complementary", { name: "Офис" })).toBeTruthy();
});

test("the_closing_drawer_is_inert_and_ignores_escape", async () => {
  const { container } = await mount();
  const slot = container.querySelector<HTMLElement>(".slot")!;
  await fireEvent.click(face(container, "exit:vpn1"));
  expect(slot.inert).toBe(false);
  await fireEvent.keyDown(window, { key: "Escape" });
  // Still drawn, but nothing in it takes a click, the focus or a key.
  expect(screen.getByRole("complementary")).toBeTruthy();
  expect(slot.inert).toBe(true);
  const handled = await fireEvent.keyDown(window, { key: "Escape" });
  expect(handled).toBe(true);
  await vi.advanceTimersByTimeAsync(300);
  expect(screen.queryByRole("complementary")).toBeNull();
  expect(slot.inert).toBe(false);
});

test("a_narrow_screen_releases_the_drawer_at_once", async () => {
  vi.stubGlobal("innerWidth", 800);
  const { container } = await mount();
  await fireEvent.click(face(container, "exit:vpn1"));
  await fireEvent.keyDown(window, { key: "Escape" });
  expect(screen.queryByRole("complementary")).toBeNull();
});
