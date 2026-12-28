import { fireEvent, render, screen, within } from "@testing-library/svelte";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { model } from "../../tests/fixtures/model";
import App from "../App.svelte";
import { guard } from "../lib/shell/guard.svelte";
import StatusPill from "../ui/StatusPill.svelte";

beforeEach(() => {
  history.replaceState(null, "", "#/map");
  vi.stubGlobal(
    "fetch",
    vi.fn(async (path: string) => {
      if (path === "/api/v2/session") return new Response(JSON.stringify({ user: "admin" }));
      if (path === "/api/v2/settings/refresh") return new Response(JSON.stringify({ resolvers: [] }));
      return new Response(JSON.stringify(model()));
    }),
  );
});
afterEach(() => {
  guard.dirty = false;
  vi.unstubAllGlobals();
  history.replaceState(null, "", location.pathname);
});

const current = () => within(screen.getByRole("navigation", { name: "Разделы" })).getByRole("link", { current: "page" });

test("rail_marks_current_screen", async () => {
  render(App);
  await vi.waitFor(() => expect(screen.getByText("Роутер на связи")).toBeTruthy());
  expect(current().getAttribute("aria-label")).toBe("Карта");
  expect(screen.getByRole("link", { name: "Журнал" }).getAttribute("href")).toBe("#/journal");
  expect(screen.getByRole("link", { name: "Настройки" }).getAttribute("href")).toBe("#/settings");
});

test("hash_change_switches_screen", async () => {
  render(App);
  await vi.waitFor(() => expect(screen.getByText("Роутер на связи")).toBeTruthy());
  location.hash = "#/journal";
  await vi.waitFor(() => expect(current().getAttribute("aria-label")).toBe("Журнал"));
  expect(screen.getByRole("heading", { level: 1, name: "Журнал" })).toBeTruthy();
  location.hash = "#/settings/dns";
  await vi.waitFor(() => expect(current().getAttribute("aria-label")).toBe("Настройки"));
});

test("back_with_dirty_drawer_asks_and_stays", async () => {
  render(App);
  await vi.waitFor(() => expect(screen.getByText("Роутер на связи")).toBeTruthy());
  guard.dirty = true;
  location.hash = "#/journal";
  const dialog = await screen.findByRole("dialog", { name: "Отменить изменения?" });
  expect(location.hash).toBe("#/map");
  await fireEvent.click(within(dialog).getByRole("button", { name: "Остаться" }));
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(current().getAttribute("aria-label")).toBe("Карта");
  expect(guard.dirty).toBe(true);
  // "Yes" goes on to where the user was heading.
  location.hash = "#/journal";
  await fireEvent.click(await within(await screen.findByRole("dialog")).findByRole("button", { name: "Отменить изменения" }));
  await vi.waitFor(() => expect(current().getAttribute("aria-label")).toBe("Журнал"));
  expect(guard.dirty).toBe(false);
});

test("status_pill_text_does_not_change_with_age", () => {
  const five = render(StatusPill, { online: true, age: 5 });
  expect(five.getByText("Роутер на связи").closest(".pill")?.getAttribute("title")).toBe("Последний опрос: 5 с назад");
  five.unmount();
  const fifty = render(StatusPill, { online: true, age: 50 });
  expect(fifty.getByText("Роутер на связи").closest(".pill")?.getAttribute("title")).toBe("Последний опрос: 50 с назад");
});

test("status_pill_stale_after_60s", () => {
  const fresh = render(StatusPill, { online: true, age: 60 });
  expect(fresh.getByText("Роутер на связи")).toBeTruthy();
  fresh.unmount();
  const stale = render(StatusPill, { online: true, age: 61 });
  expect(stale.getByText("Данные устарели").closest(".pill")?.classList.contains("stale")).toBe(true);
  stale.unmount();
  const offline = render(StatusPill, { online: false, age: 5 });
  expect(offline.getByText("Нет связи").closest(".pill")?.classList.contains("offline")).toBe(true);
});

test("apply_button_keeps_place_at_zero", async () => {
  const stub = model();
  stub.pending = 0;
  vi.stubGlobal(
    "fetch",
    vi.fn(async (path: string) =>
      path === "/api/v2/session" ? new Response(JSON.stringify({ user: "admin" })) : new Response(JSON.stringify(stub)),
    ),
  );
  render(App);
  const apply = await screen.findByRole("button", { name: "Применить · 0" });
  expect((apply as HTMLButtonElement).disabled).toBe(true);
});

/** What a browser does for Enter (on keydown) and Space (on keyup) on a button: a click. */
test("rail_overlay_is_a_modal_dialog_that_gives_the_focus_back", async () => {
  vi.stubGlobal("innerWidth", 600);
  render(App);
  await vi.waitFor(() => expect(screen.getByText("Роутер на связи")).toBeTruthy());
  const menu = screen.getByRole("button", { name: "Меню" });
  // A click, as in Safari, leaves the button unfocused: the focus comes back to it all the same.
  await fireEvent.click(menu);
  // A modal dialog in the top layer: the page under it is inert, Escape and a click beside it close it.
  const overlay = (await screen.findByRole("dialog", { name: "Разделы" })) as HTMLDialogElement;
  expect(overlay.open).toBe(true);
  await vi.waitFor(() => expect(document.activeElement?.closest("nav")).toBeTruthy());
  await fireEvent(overlay, new Event("cancel", { cancelable: true }));
  await vi.waitFor(() => expect(screen.queryByRole("dialog", { name: "Разделы" })).toBeNull());
  expect(document.activeElement).toBe(menu);
  await fireEvent.click(menu);
  // A click on the rail itself keeps it; one beside it, on the backdrop, closes it.
  await fireEvent.click(screen.getByRole("navigation", { name: "Разделы" }));
  expect(screen.queryByRole("dialog", { name: "Разделы" })).not.toBeNull();
  await fireEvent.click(await screen.findByRole("dialog", { name: "Разделы" }));
  await vi.waitFor(() => expect(screen.queryByRole("dialog", { name: "Разделы" })).toBeNull());
});

test("rail_overlay_stays_while_a_dirty_form_refuses_the_move_and_closes_when_it_happens", async () => {
  vi.stubGlobal("innerWidth", 600);
  render(App);
  await vi.waitFor(() => expect(screen.getByText("Роутер на связи")).toBeTruthy());
  await fireEvent.click(screen.getByRole("button", { name: "Меню" }));
  const overlayShown = () => screen.queryByRole("dialog", { name: "Разделы" }) !== null;
  expect(overlayShown()).toBe(true);
  guard.dirty = true;
  await fireEvent.click(screen.getByRole("link", { name: "Журнал" }));
  location.hash = "#/journal";
  const ask = () => screen.findByRole("dialog", { name: "Отменить изменения?" });
  await fireEvent.click(await within(await ask()).findByRole("button", { name: "Остаться" }));
  expect(overlayShown()).toBe(true);
  location.hash = "#/journal";
  await fireEvent.click(await within(await ask()).findByRole("button", { name: "Отменить изменения" }));
  await vi.waitFor(() => expect(overlayShown()).toBe(false));
});

test("top_bar_and_logout_work_while_the_router_is_unreachable", async () => {
  vi.stubGlobal("fetch", vi.fn(async (path: string) => (path === "/api/v2/session" ? new Response(JSON.stringify({ user: "admin" })) : new Response("x", { status: 503 }))));
  render(App);
  await vi.waitFor(() => expect(screen.getByText("Нет связи с роутером, повторяем…")).toBeTruthy());
  expect(screen.getByText("Нет связи")).toBeTruthy();
  expect((screen.getByRole("button", { name: "Применить · 0" }) as HTMLButtonElement).disabled).toBe(true);
  location.hash = "#/settings/profile";
  expect((await screen.findByRole("button", { name: "Выйти" })).closest("form")?.getAttribute("action")).toBe("/logout");
  expect(screen.getByText("admin")).toBeTruthy();
});
