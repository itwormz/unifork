import { fireEvent, render, screen, within } from "@testing-library/svelte";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { model } from "../tests/fixtures/model";
import App from "./App.svelte";
import { t } from "./lib/i18n";
import { routingLock } from "./lib/model/savelock.svelte";

beforeEach(() => {
  vi.useFakeTimers();
  vi.setSystemTime(1_000_000);
});
afterEach(() => {
  routingLock.busy = false;
  routingLock.stale = false;
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

/** The drawer is drawn until its slot has shrunk (200 ms at most). */
const closed = async () => {
  await vi.advanceTimersByTimeAsync(300);
  expect(screen.queryByRole("complementary")).toBeNull();
};

test("shows_the_shell_once_the_model_arrives", async () => {
  vi.stubGlobal("fetch", vi.fn(async () => new Response(JSON.stringify(model()))));
  render(App);
  await vi.advanceTimersByTimeAsync(0);
  expect(screen.getByText("Роутер на связи").closest("span.pill")?.getAttribute("title")).toBe("Последний опрос: 0 с назад");
  expect(screen.getByRole("button", { name: "Применить · 2" })).toBeTruthy();
  expect(screen.getByText("Устаревшие адреса: 1")).toBeTruthy();
  await vi.advanceTimersByTimeAsync(5000);
  expect(screen.getByText("Роутер на связи").closest("span.pill")?.getAttribute("title")).toBe("Последний опрос: 5 с назад");
});

test("model_unavailable_shows_retry", async () => {
  let up = false;
  const fetch = vi.fn(async () =>
    up ? new Response(JSON.stringify(model())) : new Response("router unavailable", { status: 503 }),
  );
  vi.stubGlobal("fetch", fetch);
  render(App);
  await vi.advanceTimersByTimeAsync(0);
  expect(screen.getByText("Нет связи с роутером, повторяем…")).toBeTruthy();
  const before = fetch.mock.calls.length;
  up = true;
  await vi.advanceTimersByTimeAsync(60000);
  expect(fetch.mock.calls.length).toBeGreaterThan(before);
  expect(screen.getByText("Роутер на связи")).toBeTruthy();
  expect(screen.queryByText("Нет связи с роутером, повторяем…")).toBeNull();
});

test("a_lost_connection_keeps_the_data_and_says_so", async () => {
  let up = true;
  vi.stubGlobal(
    "fetch",
    vi.fn(async () => (up ? new Response(JSON.stringify(model())) : new Response("x", { status: 503 }))),
  );
  render(App);
  await vi.advanceTimersByTimeAsync(0);
  expect(screen.getByText("Роутер на связи")).toBeTruthy();
  up = false;
  await vi.advanceTimersByTimeAsync(60000);
  expect(screen.getByText("Нет связи")).toBeTruthy();
  expect(screen.getByText("Устаревшие адреса: 1")).toBeTruthy();
});

test("only_one_drawer_is_open_at_a_time", async () => {
  vi.stubGlobal("fetch", vi.fn(async () => new Response(JSON.stringify(model()))));
  const { container } = render(App);
  await vi.advanceTimersByTimeAsync(0);
  // Links are made on the map or from the destination panel: no chain button.
  expect(screen.queryByRole("button", { name: /Цепочка/ })).toBeNull();
  const office = container.querySelector<HTMLButtonElement>('[data-key="destination:1"] > button.face')!;
  await fireEvent.click(office);
  await fireEvent.dblClick(office);
  expect(screen.queryByRole("button", { name: "Связи" })).toBeNull();
  expect(screen.getByRole("complementary", { name: "Офис" })).toBeTruthy();
  expect(screen.getAllByRole("complementary")).toHaveLength(1);

  const card = container.querySelector<HTMLButtonElement>('[data-key="exit:vpn1"] > button.face')!;
  await fireEvent.click(card);
  await fireEvent.dblClick(card);
  expect(screen.queryByRole("complementary", { name: "Офис" })).toBeNull();
  expect(screen.getAllByRole("complementary")).toHaveLength(1);
  expect(within(screen.getByRole("complementary")).getByRole("checkbox", { name: "Включён" })).toBeTruthy();
});

test("second_click_on_cards_opens_group_and_destination_editors", async () => {
  vi.stubGlobal("fetch", vi.fn(async () => new Response(JSON.stringify(model()))));
  render(App);
  await vi.advanceTimersByTimeAsync(0);
  const card = document.querySelector<HTMLButtonElement>('[data-key="group:1"] > button.face')!;
  await fireEvent.click(card);
  await fireEvent.dblClick(card);
  expect(screen.getByRole("complementary", { name: "Телефоны" })).toBeTruthy();
  await fireEvent.click(screen.getByRole("button", { name: "+ Куда" }));
  expect(screen.getByRole("complementary", { name: "Новое «Куда»" })).toBeTruthy();
  expect(screen.queryByRole("complementary", { name: "Телефоны" })).toBeNull();
});

function routes(plan: unknown[], onApply: () => Response) {
  return vi.fn(async (path: string) => {
    if (path === "/api/v2/plan") return new Response(JSON.stringify({ items: plan }));
    if (path === "/api/v2/plan/apply") return onApply();
    return new Response(JSON.stringify(model()));
  });
}

const planItem = {
  id: "destination:1",
  action: "create",
  title: "Создать правило «Офис»",
  writes_router: true,
  destinations: [1],
  blocked: null,
  needs_confirmation: false,
  addresses: 3,
  kill_switch: false,
};

test("apply_button_opens_the_queue", async () => {
  const fetch = routes([planItem], () => new Response(JSON.stringify({ items: [] })));
  vi.stubGlobal("fetch", fetch);
  render(App);
  await vi.advanceTimersByTimeAsync(0);
  await fireEvent.click(screen.getByRole("button", { name: "Применить · 2" }));
  await vi.advanceTimersByTimeAsync(0);
  expect(screen.getByRole("complementary", { name: "Очередь применения" })).toBeTruthy();
  expect(screen.getByText("В роутер: 1 правило (3 записи)")).toBeTruthy();
  expect(fetch.mock.calls.some(([path]) => path === "/api/v2/plan")).toBe(true);
});

test("storage_missing_banner_shows_once", async () => {
  const fetch = routes([planItem], () => new Response("storage not configured", { status: 503 }));
  const applies = () => fetch.mock.calls.filter(([path]) => path === "/api/v2/plan/apply").length;
  vi.stubGlobal("fetch", fetch);
  const { container } = render(App);
  await vi.advanceTimersByTimeAsync(0);
  expect(container.querySelector(".banner")).toBeNull();
  await fireEvent.click(screen.getByRole("button", { name: "Применить · 2" }));
  await vi.advanceTimersByTimeAsync(0);
  await fireEvent.click(screen.getByRole("button", { name: "Применить" }));
  await vi.advanceTimersByTimeAsync(0);
  await fireEvent.click(screen.getByRole("button", { name: "Перечитать план" }));
  await vi.advanceTimersByTimeAsync(0);
  await fireEvent.click(screen.getByRole("button", { name: "Применить" }));
  await vi.advanceTimersByTimeAsync(0);
  expect(applies()).toBe(2);
  const banners = container.querySelectorAll(".banner");
  expect(banners).toHaveLength(1);
  expect(banners[0].textContent).toContain("Изменения недоступны: не подключён том");
  // The panel says it briefly; the full text is in the banner only.
  expect(screen.getByRole("alert").textContent).toBe("Не сохранено");
  expect(screen.getAllByText(/не подключён том/)).toHaveLength(1);
});

test("a_held_panel_is_not_replaced_and_its_outcome_is_kept", async () => {
  let release!: () => void;
  const fetch = vi.fn(async (path: string, init?: RequestInit) => {
    if (init?.method === "DELETE") {
      await new Promise<void>((r) => (release = r));
      return new Response(null, { status: 204 });
    }
    return new Response(JSON.stringify(model()));
  });
  vi.stubGlobal("fetch", fetch);
  const { container } = render(App);
  await vi.advanceTimersByTimeAsync(0);
  const card = container.querySelector<HTMLButtonElement>('[data-key="exit:vpn1"] > button.face')!;
  await fireEvent.click(card);
  await fireEvent.dblClick(card);
  await fireEvent.click(screen.getByRole("button", { name: "Удалить VPN" }));
  await fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Удалить VPN" }));
  // The delete runs; the operator tries other panels meanwhile: none replaces this one.
  const line = within(container.querySelector<HTMLElement>('[data-key="group:1"]')!).getByRole("button", {
    name: "Офис → Рабочий",
    hidden: true,
  });
  await fireEvent.click(line);
  await fireEvent.click(screen.getByRole("button", { name: /Применить/ }));
  expect(screen.getByRole("complementary", { name: "Рабочий" })).toBeTruthy();
  release();
  await vi.advanceTimersByTimeAsync(0);
  // Done: the panel closed itself.
  await closed();
});

test("a_drop_saves_routing_and_opens_no_panel", async () => {
  const fetch = vi.fn(async (_path: string, init?: RequestInit) =>
    init?.method === "PUT"
      ? new Response(JSON.stringify({ error: "WAN can only be the only exit" }), { status: 422 })
      : new Response(JSON.stringify(model())),
  );
  vi.stubGlobal("fetch", fetch);
  stubLayout();
  const { container } = render(App);
  await vi.advanceTimersByTimeAsync(0);
  const at = (x: number, y: number) => ({ clientX: x, clientY: y, pointerId: 1, isPrimary: true, button: 0 });
  // Group 2 onto destination 1: sent as is, the server refuses.
  await fireEvent.pointerDown(container.querySelector<HTMLElement>('[data-key="group:2"] .port')!, at(200, 135));
  await fireEvent.pointerMove(document.body, at(350, 65));
  await fireEvent.pointerUp(document.body, at(350, 65));
  await vi.advanceTimersByTimeAsync(0);
  const put = fetch.mock.calls.find(([, init]) => init?.method === "PUT")!;
  expect(put[0]).toBe("/api/v2/destinations/1/routing");
  expect(JSON.parse(String(put[1]!.body))).toEqual({ groups: [1, 2], exits: ["vpn1"], enabled: true, kill_switch: false });
  await closed();
  expect(screen.getByRole("alert").textContent).toContain("Не удалось сохранить: WAN can only be the only exit");
});

test("one_escape_closes_the_drawer_and_deselects", async () => {
  vi.stubGlobal("fetch", vi.fn(async () => new Response(JSON.stringify(model()))));
  const { container } = render(App);
  await vi.advanceTimersByTimeAsync(0);
  const card = container.querySelector<HTMLButtonElement>('[data-key="exit:vpn1"] > button.face')!;
  await fireEvent.click(card);
  await fireEvent.dblClick(card);
  expect(screen.getByRole("complementary")).toBeTruthy();
  expect(card.getAttribute("aria-pressed")).toBe("true");

  await fireEvent.keyDown(window, { key: "Escape" });
  await closed();
  expect(card.getAttribute("aria-pressed")).toBe("false");
});

test("escape_while_a_request_runs_keeps_the_drawer", async () => {
  let release!: () => void;
  vi.stubGlobal(
    "fetch",
    vi.fn(async (_path: string, init?: RequestInit) => {
      if (init?.method === "DELETE") {
        await new Promise<void>((r) => (release = r));
        return new Response(null, { status: 204 });
      }
      return new Response(JSON.stringify(model()));
    }),
  );
  const { container } = render(App);
  await vi.advanceTimersByTimeAsync(0);
  const card = container.querySelector<HTMLButtonElement>('[data-key="exit:vpn1"] > button.face')!;
  await fireEvent.click(card);
  await fireEvent.dblClick(card);
  await fireEvent.click(screen.getByRole("button", { name: "Удалить VPN" }));
  await fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Удалить VPN" }));
  await fireEvent.keyDown(window, { key: "Escape" });
  expect(screen.getByRole("complementary", { name: "Рабочий" })).toBeTruthy();
  // The held drawer neither closes nor lets the map deselect.
  expect(card.getAttribute("aria-pressed")).toBe("true");
  expect((within(screen.getByRole("complementary")).getAllByRole("button", { name: "Закрыть" })[0] as HTMLButtonElement).disabled).toBe(true);
  release();
  await vi.advanceTimersByTimeAsync(0);
  await closed();
});

test("a_confirm_holds_the_drawer_until_it_is_answered", async () => {
  vi.stubGlobal("fetch", vi.fn(async (path: string) => new Response(JSON.stringify(path === "/api/v2/plan" ? { items: [] } : model()))));
  const { container } = render(App);
  await vi.advanceTimersByTimeAsync(0);
  await fireEvent.click(screen.getByRole("button", { name: "Применить · 2" }));
  await vi.advanceTimersByTimeAsync(0);
  await fireEvent.click(screen.getByRole("button", { name: "Сбросить черновики" }));
  expect(screen.getByRole("dialog")).toBeTruthy();
  await fireEvent.click(container.querySelector<HTMLButtonElement>('[data-key="destination:4"] > button.face')!);
  expect(screen.getByRole("complementary", { name: "Очередь применения" })).toBeTruthy();
  await fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Отмена" }));
  await fireEvent.click(container.querySelector<HTMLButtonElement>('[data-key="destination:4"] > button.face')!);
  expect(screen.getByRole("complementary", { name: "Список" })).toBeTruthy();
});

/** Cards in three columns, 200×50 each, 70 px apart, in model order. */
function stubLayout() {
  const column: Record<string, number> = { group: 0, destination: 300, exit: 600 };
  const order: Record<string, string[]> = { group: ["1", "2"], destination: ["1", "2", "3", "4", "5"], exit: ["wan1", "vpn1", "vpn2"] };
  vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(function (this: Element) {
    const key = (this as HTMLElement).dataset?.key;
    let [x, y, w, h] = [0, 0, 0, 0];
    if (key) {
      const [kind, id] = key.split(":");
      [x, y, w, h] = [column[kind], 40 + order[kind].indexOf(id) * 70, 200, 50];
    }
    return { x, y, left: x, top: y, width: w, height: h, right: x + w, bottom: y + h, toJSON() {} } as DOMRect;
  });
}


test("shows an available release in the rail and About navigation", async () => {
  vi.stubGlobal("fetch", vi.fn(async (url: string) => {
    if (url.endsWith("/about/updates")) return Response.json({
      enabled: true, available: true, checked_at: 1, failed: false,
      automatic: false, unavailable: null, installation: { state: "idle" },
      latest: { version: "0.0.2", notes: "", url: "" },
    });
    return Response.json(model());
  }));
  history.replaceState(null, "", "#/settings/profile");
  render(App);
  await vi.advanceTimersByTimeAsync(0);
  expect(screen.getByRole("link", { name: t("about.railUpdate") })).toBeTruthy();
  const about = screen.getByRole("link", { name: (name) => name.startsWith(t("settings.tab.about")) });
  expect(within(about).getByText(t("about.new"))).toBeTruthy();
  history.replaceState(null, "", "#/map");
});
