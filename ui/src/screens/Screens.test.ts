import { t } from "../lib/i18n";
import { fireEvent, render, screen, within } from "@testing-library/svelte";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { model } from "../../tests/fixtures/model";
import App from "../App.svelte";
import { guard, setAsker } from "../lib/shell/guard.svelte";
import { startRouting } from "../lib/shell/route.svelte";
import type { EventView, RefreshSettings, RouterInfo, RouterSettings } from "../lib/server/types";
import JournalScreen from "./JournalScreen.svelte";
import SettingsScreen from "./SettingsScreen.svelte";
import source from "./SettingsScreen.svelte?raw";
import listSource from "../components/EventList.svelte?raw";
import { item } from "../../tests/fixtures/plan";

const settings: RefreshSettings = {
  resolvers: ["192.0.2.53"],
  ttl_min: 300,
  ttl_max: 3600,
  list_minutes: 60,
  stale_after: 3,
  shrink: 0.5,
  grow: 3,
  widest_v4: 8,
  widest_v6: 32,
  keep_days: 30,
  keep_count: 20,
};

function fakeApi() {
  return {
    routerInfo: vi.fn(async () => ({
      kind: "unifi",
      controller: "https://192.0.2.1",
      site: "default",
      auth: "token",
      ca_pinned: true,
      capabilities: { kill_switch: true, router_domains: false, rule_order: "Undocumented", max_addresses: 500 },
    }) as RouterInfo),
    routerCheck: vi.fn(async () => ({ ok: true as const, networks: 1, exits: 1, rules: 1 })),
    getRouterSettings: vi.fn(async (): Promise<RouterSettings> => ({ self_device: null, detected: null })),
    saveRouterSettings: vi.fn(async (b: Pick<RouterSettings, "self_device">): Promise<RouterSettings> => ({ ...b, detected: null })),
    refreshSettings: vi.fn(async () => settings),
    addressRefreshStatus: vi.fn(async () => ({ last_success: null, next_due: null, errors: {} })),
    refreshAddressesNow: vi.fn(async () => ({ last_success: null, next_due: null, errors: {} })),
    saveRefreshSettings: vi.fn(async (s: RefreshSettings) => s),
    previewDestination: vi.fn(async () => ({ entries: [], dropped: [], errors: [], over_limit: false })),
  };
}

beforeEach(() => {
  history.replaceState(null, "", "#/settings/dns");
});
afterEach(() => {
  guard.dirty = false;
  vi.unstubAllGlobals();
  history.replaceState(null, "", location.pathname);
});

test("settings_sections_in_left_list_no_wrap", () => {
  render(SettingsScreen, { api: fakeApi(), section: "dns" });
  const nav = screen.getByRole("navigation", { name: "Разделы настроек" });
  const links = Array.from(nav.querySelectorAll("a"));
  expect(links.map((a) => a.getAttribute("href"))).toEqual([
    "#/settings/router",
    "#/settings/dns",
    "#/settings/refresh",
    "#/settings/notifications",
    "#/settings/profile",
    "#/settings/data",
    "#/settings/about",
  ]);
  expect(links.filter((a) => a.getAttribute("aria-current") === "page").map((a) => a.textContent)).toEqual(["DNS"]);
  // jsdom applies no component styles: the rule is read from the source.
  expect(source).toMatch(/a \{[^}]*white-space: nowrap/);
});

test("settings_section_from_hash", async () => {
  history.replaceState(null, "", "#/settings/refresh");
  vi.stubGlobal(
    "fetch",
    vi.fn(async (path: string) => {
      if (path === "/api/v2/session") return new Response(JSON.stringify({ user: "admin" }));
      if (path === "/api/v2/settings/refresh/status") return Response.json({ last_success: null, next_due: null, errors: {} });
      if (path === "/api/v2/settings/refresh") return new Response(JSON.stringify(settings));
      return new Response(JSON.stringify(model()));
    }),
  );
  render(App);
  expect(await screen.findByLabelText(t("refresh.ttlMin"))).toBeTruthy();
  expect(screen.getByRole("link", { current: "page", name: t("settings.tab.refresh") })).toBeTruthy();
});

test("dirty_section_asks_before_leaving", async () => {
  const ask = vi.fn(async () => false);
  setAsker(ask);
  const stop = startRouting();
  render(SettingsScreen, { api: fakeApi(), section: "dns" });
  const box = (await screen.findByLabelText("Резолверы по умолчанию")) as HTMLTextAreaElement;
  expect(guard.dirty).toBe(false);
  await fireEvent.input(box, { target: { value: "192.0.2.1" } });
  await vi.waitFor(() => expect(guard.dirty).toBe(true));
  await fireEvent.click(screen.getByRole("link", { name: "Роутер" }));
  await vi.waitFor(() => expect(ask).toHaveBeenCalledOnce());
  expect(location.hash).toBe("#/settings/dns");
  expect(box.value).toBe("192.0.2.1");
  stop();
});

test("section_cancel_restores_values", async () => {
  const api = fakeApi();
  render(SettingsScreen, { api, section: "dns" });
  const box = (await screen.findByLabelText("Резолверы по умолчанию")) as HTMLTextAreaElement;
  await fireEvent.input(box, { target: { value: "192.0.2.1" } });
  await vi.waitFor(() => expect(guard.dirty).toBe(true));
  await fireEvent.click(screen.getByRole("button", { name: "Отмена" }));
  expect(box.value).toBe("192.0.2.53");
  await vi.waitFor(() => expect(guard.dirty).toBe(false));
  expect(api.saveRefreshSettings).not.toHaveBeenCalled();
});

test("section_footer_order_cancel_then_save", async () => {
  render(SettingsScreen, { api: fakeApi(), section: "refresh" });
  await screen.findByLabelText(t("refresh.ttlMin"));
  const footer = screen.getByRole("button", { name: t("settings.save") }).closest("footer")!;
  const names = within(footer).getAllByRole("button").map((b) => b.textContent?.trim());
  expect(names).toEqual([t("common.cancel"), t("settings.save")]);
});

test("profile_appearance_applies_instantly_without_footer", async () => {
  render(SettingsScreen, { api: fakeApi(), section: "profile" });
  expect(screen.queryByRole("button", { name: "Сохранить" })).toBeNull();
  expect(screen.queryByRole("button", { name: "Отмена" })).toBeNull();
  await fireEvent.click(screen.getByRole("radio", { name: "Светлая" }));
  expect(document.documentElement.getAttribute("data-theme")).toBe("light");
  expect(guard.dirty).toBe(false);
});

test("journal_rows_fixed_height_time_tabular", async () => {
  const events: EventView[] = [
    { id: 1, at: 1_700_000_000, level: "info", kind: "x", object: "router", params: {}, text: "раз" },
    { id: 2, at: 1_700_000_100, level: "warn", kind: "x", object: "router", params: {}, text: "два" },
  ];
  const { container } = render(JournalScreen, { model: model(), api: { events: vi.fn(async () => events) } });
  await screen.findByText("раз");
  const rows = Array.from(container.querySelectorAll("li"));
  expect(rows).toHaveLength(2);
  for (const li of rows) {
    expect(li.classList.contains("fixed")).toBe(true);
  }
  expect(container.querySelectorAll("time")).toHaveLength(2);
  expect(listSource).toMatch(/time \{[^}]*font-variant-numeric: tabular-nums/);
});

test("leaving_the_map_closes_the_side_panel", async () => {
  history.replaceState(null, "", "#/map");
  vi.stubGlobal(
    "fetch",
    vi.fn(async (path: string) => {
      if (path === "/api/v2/session") return new Response(JSON.stringify({ user: "admin" }));
      if (path === "/api/v2/plan") return new Response(JSON.stringify({ items: [] }));
      return new Response(JSON.stringify(model()));
    }),
  );
  render(App);
  await fireEvent.click(await screen.findByRole("button", { name: /Применить/ }));
  expect(await screen.findByRole("complementary")).toBeTruthy();
  location.hash = "#/journal";
  await vi.waitFor(() => expect(screen.queryByRole("complementary")).toBeNull());
});

test("held_drawer_outlives_the_screen_change_until_its_request_ends", async () => {
  history.replaceState(null, "", "#/map");
  let finish!: () => void;
  let models = 0;
  vi.stubGlobal(
    "fetch",
    vi.fn(async (path: string, init?: RequestInit) => {
      if (path === "/api/v2/session") return new Response(JSON.stringify({ user: "admin" }));
      if (path === "/api/v2/plan") return new Response(JSON.stringify({ items: [item({ id: "a" })] }));
      if (path === "/api/v2/plan/apply" && init?.method === "POST") {
        await new Promise<void>((r) => (finish = r));
        return new Response(JSON.stringify({ items: [] }));
      }
      models++;
      return new Response(JSON.stringify(model()));
    }),
  );
  render(App);
  await fireEvent.click(await screen.findByRole("button", { name: /Применить/ }));
  const panel = await screen.findByRole("complementary");
  const apply = await within(panel).findByRole("button", { name: "Применить" });
  await vi.waitFor(() => expect((apply as HTMLButtonElement).disabled).toBe(false));
  await fireEvent.click(apply);
  await vi.waitFor(() => expect(finish).toBeTypeOf("function"));
  const before = models;
  location.hash = "#/journal";
  await screen.findByRole("heading", { level: 1, name: "Журнал" });
  // Still up over the new screen: its outcome is not lost.
  expect(screen.getByRole("complementary")).toBeTruthy();
  finish();
  // The outcome was handled (the model re-read), then the drawer closed (not the map: it goes with the screen).
  await vi.waitFor(() => expect(models).toBeGreaterThan(before));
  await vi.waitFor(() => expect(screen.queryByRole("complementary")).toBeNull());
});

test("held_drawer_stays_when_the_map_is_back_before_its_request_ends", async () => {
  history.replaceState(null, "", "#/map");
  let finish!: () => void;
  vi.stubGlobal(
    "fetch",
    vi.fn(async (path: string, init?: RequestInit) => {
      if (path === "/api/v2/session") return new Response(JSON.stringify({ user: "admin" }));
      if (path === "/api/v2/plan") return new Response(JSON.stringify({ items: [item({ id: "a" })] }));
      if (path === "/api/v2/plan/apply" && init?.method === "POST") {
        await new Promise<void>((r) => (finish = r));
        return new Response(JSON.stringify({ items: [] }));
      }
      return new Response(JSON.stringify(model()));
    }),
  );
  render(App);
  await fireEvent.click(await screen.findByRole("button", { name: /Применить/ }));
  const apply = await within(await screen.findByRole("complementary")).findByRole("button", { name: "Применить" });
  await vi.waitFor(() => expect((apply as HTMLButtonElement).disabled).toBe(false));
  await fireEvent.click(apply);
  await vi.waitFor(() => expect(finish).toBeTypeOf("function"));
  location.hash = "#/journal";
  await screen.findByRole("heading", { level: 1, name: "Журнал" });
  location.hash = "#/map";
  await vi.waitFor(() => expect(screen.queryByRole("heading", { level: 1, name: "Журнал" })).toBeNull());
  finish();
  await new Promise((r) => setTimeout(r, 400));
  // The screen is the map again: the request ended, and the drawer is still the operator's.
  expect(screen.getByRole("complementary")).toBeTruthy();
});
