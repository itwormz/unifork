import { fireEvent, render, screen, within } from "@testing-library/svelte";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { model } from "../../tests/fixtures/model";
import App from "../App.svelte";
import { ApiError } from "../lib/server/api";
import { guard } from "../lib/shell/guard.svelte";
import { routingLock } from "../lib/model/savelock.svelte";
import type { Preview } from "../lib/server/types";
import DestinationSettings from "./DestinationSettings.svelte";
import ExitSettings from "./ExitSettings.svelte";
import GroupSettings from "./GroupSettings.svelte";

afterEach(() => {
  guard.dirty = false;
  routingLock.busy = false;
  routingLock.stale = false;
});

function fakeApi() {
  return {
    saveDestination: vi.fn(async (id: number | null, _body: unknown) => id ?? 7),
    saveRouting: vi.fn(async (_id: number, _body: unknown) => {}),
    saveGroup: vi.fn(async (_id: number | null, _body: unknown) => 1),
    remove: vi.fn(async (_kind: string, _id: number) => {}),
    deleteVpn: vi.fn(async (_id: string) => {}),
    setExitEnabled: vi.fn(async (_id: string, _on: boolean) => {}),
    setExitLabel: vi.fn(async (_id: string, _label: string) => {}),
    destinationVersions: vi.fn(async () => []),
    destinationVersion: vi.fn(async () => {
      throw new Error("not used");
    }),
    refreshDestination: vi.fn(async () => ({ outcome: "unchanged" as const, version: null, reason: null, sync: null })),
    acceptVersion: vi.fn(async () => []),
    previewDestination: vi.fn(async (): Promise<Preview> => ({ entries: [], dropped: [], errors: [], over_limit: false })),
  };
}
type Api = ReturnType<typeof fakeApi>;

const props = <T extends object>(extra: T) => ({ model: model(), onchanged: vi.fn(async () => true), onclose: vi.fn(), api: fakeApi(), ...extra });
const mountDestination = (id: number | null, extra: Record<string, unknown> = {}) => {
  const p = props({ destinationId: id, ...extra });
  return { p, ...render(DestinationSettings, p as never) };
};
const save = () => fireEvent.click(screen.getByRole("button", { name: "Сохранить" }));
const control = (name: string) => screen.getByRole("button", { name }) as HTMLButtonElement;
const twoExits = () => {
  const m = model();
  m.destinations[0].applied!.exits = ["vpn1", "vpn2"];
  return m;
};
const confirmDelete = async (name = "Удалить") => fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name }));

test("destination_save_writes_fields_only", async () => {
  const { p } = mountDestination(1);
  const api = p.api as Api;
  await fireEvent.input(screen.getByLabelText("Имя"), { target: { value: "Офис 2" } });
  await save();
  await vi.waitFor(() => expect(p.onchanged).toHaveBeenCalled());
  expect(api.saveDestination).toHaveBeenCalledTimes(1);
  expect(api.saveDestination.mock.calls[0][0]).toBe(1);
  // The links are not the Settings' business: nothing goes to the routing.
  expect(api.saveRouting).not.toHaveBeenCalled();
  await vi.waitFor(() => expect(guard.dirty).toBe(false));
});

test("only_changed_parts_are_written", async () => {
  const { p } = mountDestination(1);
  await fireEvent.input(screen.getByLabelText("Имя"), { target: { value: "Офис 2" } });
  await save();
  await vi.waitFor(() => expect(p.onchanged).toHaveBeenCalled());
  expect((p.api as Api).saveDestination).toHaveBeenCalledTimes(1);
  expect((p.api as Api).saveRouting).not.toHaveBeenCalled();
});

test("save_without_edits_writes_nothing", async () => {
  const { p } = mountDestination(1);
  await save();
  expect((p.api as Api).saveDestination).not.toHaveBeenCalled();
  expect((p.api as Api).saveRouting).not.toHaveBeenCalled();
});

test("routing_failure_keeps_form_dirty_with_error", async () => {
  const api = fakeApi();
  api.saveRouting.mockRejectedValueOnce(new ApiError(422, "Не удалось сохранить: WAN can only be the only exit", undefined, "other", "WAN can only be the only exit"));
  const { p } = mountDestination(1, { api });
  await fireEvent.input(screen.getByLabelText("Имя"), { target: { value: "Офис 2" } });
  await fireEvent.click(screen.getByRole("checkbox", { name: "Kill Switch" }));
  await save();
  expect((await screen.findByRole("alert")).textContent).toContain("WAN can only be the only exit");
  // The fields went into the draft; the form stays unsaved.
  expect(api.saveDestination).toHaveBeenCalledTimes(1);
  await vi.waitFor(() => expect(p.onchanged).toHaveBeenCalled());
  expect(guard.dirty).toBe(true);
  expect((screen.getByLabelText("Имя") as HTMLInputElement).value).toBe("Офис 2");
  // Saving again writes only the rule.
  await save();
  await vi.waitFor(() => expect(api.saveRouting).toHaveBeenCalledTimes(2));
  expect(api.saveDestination).toHaveBeenCalledTimes(1);
  await vi.waitFor(() => expect(guard.dirty).toBe(false));
});

test("a_new_destination_is_created_without_links", async () => {
  const { p } = mountDestination(null);
  await fireEvent.input(screen.getByLabelText("Имя"), { target: { value: "Новое" } });
  await fireEvent.input(screen.getByLabelText("Значения"), { target: { value: "example.org" } });
  await save();
  await vi.waitFor(() => expect((p.api as Api).saveDestination).toHaveBeenCalledWith(null, expect.objectContaining({ name: "Новое" })));
  // No links yet: the user connects it on the map or in the Overview.
  expect((p.api as Api).saveRouting).not.toHaveBeenCalled();
  await vi.waitFor(() => expect(p.onclose).toHaveBeenCalled());
});

test("cancel_restores_model_values", async () => {
  mountDestination(1);
  await fireEvent.input(screen.getByLabelText("Имя"), { target: { value: "Другое" } });
  await fireEvent.click(screen.getByRole("checkbox", { name: "Kill Switch" }));
  expect(guard.dirty).toBe(true);
  await fireEvent.click(control("Отмена"));
  expect((screen.getByLabelText("Имя") as HTMLInputElement).value).toBe("Офис");
  expect((screen.getByRole("checkbox", { name: "Kill Switch" }) as HTMLInputElement).checked).toBe(false);
  await vi.waitFor(() => expect(guard.dirty).toBe(false));
});

test("poll_keeps_dirty_form", async () => {
  const { rerender } = mountDestination(1);
  const name = screen.getByLabelText("Имя") as HTMLInputElement;
  await fireEvent.input(name, { target: { value: "Печатаю" } });
  const next = model();
  next.destinations[0].applied!.name = "Из опроса";
  next.destinations[0].applied!.groups = [];
  await rerender({ model: next });
  expect(name.value).toBe("Печатаю");
  // Not dirty: the form follows the model.
  await fireEvent.click(control("Отмена"));
  await rerender({ model: next });
  expect(name.value).toBe("Из опроса");
});

test("the_type_is_a_select_and_changing_it_updates_the_form", async () => {
  const { p } = mountDestination(null);
  const type = screen.getByLabelText("Тип") as HTMLSelectElement;
  expect(type.tagName).toBe("SELECT");
  expect([...type.options].map((o) => o.value)).toEqual(["Domains", "RouterDomains", "Addresses", "List", "Everything"]);
  await fireEvent.change(type, { target: { value: "List" } });
  expect(screen.getByLabelText("Ссылка на список")).toBeTruthy();
  expect(guard.dirty).toBe(true);
  await fireEvent.input(screen.getByLabelText("Имя"), { target: { value: "Блок" } });
  await fireEvent.input(screen.getByLabelText("Ссылка на список"), { target: { value: "https://lists.example.com/a.txt" } });
  await save();
  await vi.waitFor(() => expect((p.api as Api).saveDestination).toHaveBeenCalled());
  expect((p.api as Api).saveDestination).toHaveBeenCalledWith(null, expect.objectContaining({ kind: "List", list_url: "https://lists.example.com/a.txt" }));
});

test("enter_in_device_search_does_not_save", async () => {
  const api = fakeApi();
  render(GroupSettings, props({ groupId: null, api }) as never);
  await fireEvent.input(screen.getByLabelText("Имя"), { target: { value: "Гости" } });
  await fireEvent.click(screen.getByRole("checkbox", { name: /LAN/ }));
  const search = screen.getByRole("searchbox");
  await fireEvent.input(search, { target: { value: "Pixel" } });
  await fireEvent.keyDown(search, { key: "Enter" });
  expect(api.saveGroup).not.toHaveBeenCalled();
  // Enter in the name field still saves.
  await fireEvent.keyDown(screen.getByLabelText("Имя"), { key: "Enter" });
  await vi.waitFor(() => expect(api.saveGroup).toHaveBeenCalledTimes(1));
});

test("enabled_and_kill_switch_checkboxes_are_part_of_the_save", async () => {
  const { p } = mountDestination(4);
  const enabled = screen.getByRole("checkbox", { name: "Включено" }) as HTMLInputElement;
  expect(enabled.checked).toBe(false);
  await fireEvent.click(enabled);
  expect((p.api as Api).saveRouting).not.toHaveBeenCalled();
  expect(guard.dirty).toBe(true);
  await save();
  await vi.waitFor(() => expect((p.api as Api).saveRouting).toHaveBeenCalled());
  expect((p.api as Api).saveRouting).toHaveBeenCalledWith(4, { groups: [2], exits: ["wan1"], enabled: true, kill_switch: false });

});

test("kill_switch_checkbox_is_saved_with_one_exit", async () => {
  const { p } = mountDestination(1);
  await fireEvent.click(screen.getByRole("checkbox", { name: "Kill Switch" }));
  await save();
  await vi.waitFor(() => expect((p.api as Api).saveRouting).toHaveBeenCalled());
  expect((p.api as Api).saveRouting).toHaveBeenCalledWith(1, { groups: [1], exits: ["vpn1"], enabled: true, kill_switch: true });
});

test("kill_switch_is_a_choice_with_two_exits", async () => {
  const m = twoExits();
  m.destinations[0].applied!.kill_switch = false;
  const { p } = mountDestination(1, { model: m });
  const box = screen.getByRole("checkbox", { name: "Kill Switch" });
  expect(screen.getByText(/трафик идёт через WAN/)).toBeTruthy();
  await fireEvent.click(box);
  expect(screen.queryByText(/трафик идёт через WAN/)).toBeNull();
  await save();
  await vi.waitFor(() => expect((p.api as Api).saveRouting).toHaveBeenCalled());
  expect((p.api as Api).saveRouting).toHaveBeenCalledWith(1, expect.objectContaining({ kill_switch: true }));
});

test("settings_show_no_links", () => {
  mountDestination(1);
  expect(screen.queryByRole("heading", { name: "Кто" })).toBeNull();
  expect(screen.queryByRole("heading", { name: "Через что, по порядку" })).toBeNull();
  expect(screen.queryByRole("list", { name: "Через что, по порядку" })).toBeNull();
  expect(screen.getByRole("heading", { name: "Правило" })).toBeTruthy();
});

test("read_only_destination_has_no_rule_edits", () => {
  const m = model();
  m.destinations[1].applied!.read_only = "rule-7";
  mountDestination(2, { model: m });
  expect(screen.getByText(/UniFork его не меняет/)).toBeTruthy();
  expect((screen.getByRole("checkbox", { name: "Включено" }) as HTMLInputElement).disabled).toBe(true);
  expect((screen.getByRole("checkbox", { name: "Kill Switch" }) as HTMLInputElement).disabled).toBe(true);
  expect(control("Сохранить").disabled).toBe(true);
  expect(screen.queryByRole("button", { name: "Удалить" })).toBeNull();
});

test("saving_the_rule_while_the_routing_is_locked_is_refused_with_the_reason", async () => {
  const { p } = mountDestination(1);
  await fireEvent.click(screen.getByRole("checkbox", { name: "Kill Switch" }));
  routingLock.busy = true;
  await save();
  expect((p.api as Api).saveRouting).not.toHaveBeenCalled();
  expect((await screen.findByRole("alert")).textContent).toContain("Подождите");
});

test("saving_the_rule_holds_the_routing_lock_until_the_model_is_read", async () => {
  let read!: (ok: boolean) => void;
  const onchanged = vi.fn(() => new Promise<boolean>((r) => (read = r)));
  mountDestination(1, { onchanged });
  await fireEvent.click(screen.getByRole("checkbox", { name: "Kill Switch" }));
  await save();
  await vi.waitFor(() => expect(onchanged).toHaveBeenCalled());
  expect(routingLock.busy).toBe(true);
  read(false);
  await vi.waitFor(() => expect(routingLock.busy).toBe(false));
  // The save went through but the model is old: the next edit would build on it.
  expect(routingLock.stale).toBe(true);
});

test("save_is_not_submitted_twice_while_busy", async () => {
  const api = fakeApi();
  let done!: (id: number) => void;
  api.saveDestination.mockImplementation(() => new Promise<number>((r) => (done = r)));
  mountDestination(1, { api });
  await fireEvent.input(screen.getByLabelText("Имя"), { target: { value: "Офис 2" } });
  await save();
  await fireEvent.click(control("Сохранить"));
  await fireEvent.keyDown(screen.getByLabelText("Имя"), { key: "Enter" });
  expect(api.saveDestination).toHaveBeenCalledTimes(1);
  done(1);
  await vi.waitFor(() => expect(guard.dirty).toBe(false));
});

test("delete_destination_confirms_then_removes_and_closes", async () => {
  const { p } = mountDestination(2);
  await fireEvent.click(control("Удалить"));
  expect((p.api as Api).remove).not.toHaveBeenCalled();
  await confirmDelete();
  expect((p.api as Api).remove).toHaveBeenCalledWith("destinations", 2);
  await vi.waitFor(() => expect(p.onclose).toHaveBeenCalled());
  expect(p.onchanged).toHaveBeenCalled();
});

test("a_draft_destination_can_be_deleted_and_a_failed_delete_keeps_the_drawer", async () => {
  const api = fakeApi();
  api.remove.mockRejectedValueOnce(new ApiError(500, "сбой"));
  const { p } = mountDestination(5, { api });
  await fireEvent.click(control("Удалить"));
  await confirmDelete();
  expect(await screen.findByRole("alert")).toBeTruthy();
  expect(p.onclose).not.toHaveBeenCalled();
  await fireEvent.click(control("Удалить"));
  await confirmDelete();
  await vi.waitFor(() => expect(p.onclose).toHaveBeenCalled());
  expect(api.remove).toHaveBeenLastCalledWith("destinations", 5);
});

test("a_new_destination_and_one_marked_for_deletion_have_no_delete_button", () => {
  mountDestination(null);
  expect(screen.queryByRole("button", { name: "Удалить" })).toBeNull();
  const m = model();
  m.destinations[1].draft = "Delete";
  render(DestinationSettings, props({ destinationId: 2, model: m }) as never);
  expect(screen.queryAllByRole("button", { name: "Удалить" })).toHaveLength(0);
  expect(screen.getByText("удаление ждёт применения")).toBeTruthy();
});

test("delete_group_confirms_first_and_a_failure_keeps_the_drawer", async () => {
  const api = fakeApi();
  api.remove.mockRejectedValueOnce(new ApiError(500, "сбой"));
  const p = props({ groupId: 1, api });
  render(GroupSettings, p as never);
  await fireEvent.click(control("Удалить"));
  expect(api.remove).not.toHaveBeenCalled();
  await confirmDelete();
  expect(await screen.findByRole("alert")).toBeTruthy();
  expect(p.onclose).not.toHaveBeenCalled();
  await fireEvent.click(control("Удалить"));
  await confirmDelete();
  await vi.waitFor(() => expect(p.onclose).toHaveBeenCalled());
  expect(api.remove).toHaveBeenLastCalledWith("groups", 1);
});

const mountExit = (id: string, extra: Record<string, unknown> = {}) => {
  const p = props({ exitId: id, ...extra });
  return { p, ...render(ExitSettings, p as never) };
};

test("exit_router_actions_are_immediate_not_in_save", async () => {
  const { p } = mountExit("vpn1");
  const api = p.api as Api;
  await fireEvent.click(screen.getByRole("checkbox", { name: "Включён" }));
  expect(api.setExitEnabled).not.toHaveBeenCalled();
  await fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Выключить" }));
  expect(api.setExitEnabled).toHaveBeenCalledWith("vpn1", false);
  await vi.waitFor(() => expect(p.onchanged).toHaveBeenCalled());
  // The toggle is not a draft: nothing is unsaved and Save writes nothing.
  expect(guard.dirty).toBe(false);
  await save();
  expect(api.setExitLabel).not.toHaveBeenCalled();
  expect(api.setExitEnabled).toHaveBeenCalledTimes(1);
});

test("exit_label_saved_by_save_button", async () => {
  const { p } = mountExit("vpn1");
  const api = p.api as Api;
  const input = screen.getByLabelText("Подпись") as HTMLInputElement;
  await fireEvent.input(input, { target: { value: "Новая" } });
  await fireEvent.blur(input);
  expect(api.setExitLabel).not.toHaveBeenCalled();
  expect(guard.dirty).toBe(true);
  await save();
  expect(api.setExitLabel).toHaveBeenCalledWith("vpn1", "Новая");
  await vi.waitFor(() => expect(guard.dirty).toBe(false));
});

test("exit_router_section_has_the_vpn_delete_only_for_a_vpn", () => {
  mountExit("vpn1");
  expect(screen.getByRole("heading", { name: "На роутере" })).toBeTruthy();
  expect(screen.getByRole("button", { name: "Удалить VPN" })).toBeTruthy();
  // The footer of an exit has no «Удалить»: the router action is its own.
  expect(screen.queryByRole("button", { name: "Удалить" })).toBeNull();
});

test("wan_has_no_toggle_and_no_delete", () => {
  mountExit("wan1");
  expect(screen.queryByRole("checkbox", { name: "Включён" })).toBeNull();
  expect(screen.queryByRole("button", { name: "Удалить VPN" })).toBeNull();
});

describe("in the app", () => {
  type Fetch = (path: string, init?: RequestInit) => Promise<Response>;
  beforeEach(() => {
    // jsdom has no Web Animations: the cards' `animate:flip` needs it once the model changes.
    Element.prototype.getAnimations = () => [];
    vi.useFakeTimers();
    vi.setSystemTime(1_000_000);
    history.replaceState(null, "", "#/map");
    const answer = vi.fn<Fetch>(async (path) => {
      if (path === "/api/v2/session") return new Response(JSON.stringify({ user: "admin" }));
      if (path === "/api/v2/plan") return new Response(JSON.stringify({ items: [] }));
      if (path.startsWith("/api/v2/events")) return new Response(JSON.stringify({ events: [] }));
      if (path.endsWith("/versions")) return new Response("[]");
      return new Response(JSON.stringify(model()));
    });
    vi.stubGlobal("fetch", answer);
  });
  afterEach(() => {
    vi.restoreAllMocks();
    vi.useRealTimers();
    vi.unstubAllGlobals();
    history.replaceState(null, "", location.pathname);
  });

  const mountApp = async () => {
    const view = render(App);
    await vi.advanceTimersByTimeAsync(0);
    return view;
  };
  const face = (container: HTMLElement, key: string) => container.querySelector<HTMLButtonElement>(`[data-key="${key}"] > button.face`)!;
  const drawer = () => screen.getByRole("complementary");

  test("create_via_plus_opens_settings_only", async () => {
    await mountApp();
    await fireEvent.click(screen.getByRole("button", { name: "+ Куда" }));
    expect(within(drawer()).getByLabelText("Имя")).toBeTruthy();
    // No tabs, and the footer has no Delete: nothing exists to delete yet.
    expect(within(drawer()).queryByRole("tab")).toBeNull();
    expect(within(drawer()).queryByRole("button", { name: "Удалить" })).toBeNull();
    expect(within(drawer()).getByRole("button", { name: "Сохранить" })).toBeTruthy();
    await fireEvent.click(within(drawer()).getByRole("button", { name: "Закрыть" }));
    await vi.advanceTimersByTimeAsync(0);
    await fireEvent.click(screen.getByRole("button", { name: "+ группа" }));
    expect(within(drawer()).queryByRole("tab", { name: "Обзор" })).toBeNull();
    expect(within(drawer()).queryByRole("tab", { name: "Журнал" })).toBeNull();
  });

  test("the_footer_is_in_the_drawer_in_the_order_delete_cancel_save", async () => {
    const { container } = await mountApp();
    await fireEvent.dblClick(face(container, "group:1"));
    const footer = drawer().querySelector("footer")!;
    expect([...footer.querySelectorAll("button")].map((b) => b.textContent!.trim())).toEqual(["Удалить", "Отмена", "Сохранить"]);
    // The tab «Обзор» has no footer.
    await fireEvent.click(within(drawer()).getByRole("tab", { name: "Обзор" }));
    expect(drawer().querySelector("footer")).toBeNull();
  });

  test("switching_object_with_dirty_form_asks", async () => {
    const { container } = await mountApp();
    await fireEvent.dblClick(face(container, "destination:1"));
    await fireEvent.input(within(drawer()).getByLabelText("Имя"), { target: { value: "Офис 2" } });
    await vi.advanceTimersByTimeAsync(0);
    expect(guard.dirty).toBe(true);
    await fireEvent.click(face(container, "destination:3"));
    const dialog = await screen.findByRole("dialog", { name: "Отменить изменения?" });
    await fireEvent.click(within(dialog).getByRole("button", { name: "Остаться" }));
    await vi.advanceTimersByTimeAsync(0);
    expect(screen.getByRole("complementary", { name: "Офис" })).toBeTruthy();
    expect((within(drawer()).getByLabelText("Имя") as HTMLInputElement).value).toBe("Офис 2");
  });

  test("discard_does_not_close_the_drawer_while_a_save_runs", async () => {
    let finish!: () => void;
    vi.stubGlobal(
      "fetch",
      vi.fn<Fetch>(async (path, init) => {
        if (path === "/api/v2/destinations/1" && init?.method === "PUT") await new Promise<void>((r) => (finish = r));
        if (path === "/api/v2/destinations/1") return new Response(JSON.stringify({ id: 1 }));
        if (path === "/api/v2/session") return new Response(JSON.stringify({ user: "admin" }));
        if (path === "/api/v2/plan") return new Response(JSON.stringify({ items: [] }));
        if (path.startsWith("/api/v2/events")) return new Response(JSON.stringify({ events: [] }));
        if (path.endsWith("/versions")) return new Response("[]");
        return new Response(JSON.stringify(model()));
      }),
    );
    const { container } = await mountApp();
    await fireEvent.dblClick(face(container, "destination:1"));
    await fireEvent.input(within(drawer()).getByLabelText("Имя"), { target: { value: "Офис 2" } });
    await fireEvent.click(within(drawer()).getByRole("button", { name: "Сохранить" }));
    await vi.advanceTimersByTimeAsync(0);
    // A held drawer ignores Escape and the other card: the outcome of the save must stay.
    await fireEvent.keyDown(window, { key: "Escape" });
    await fireEvent.click(face(container, "destination:3"));
    await vi.advanceTimersByTimeAsync(0);
    expect(screen.queryByRole("dialog", { name: "Отменить изменения?" })).toBeNull();
    expect(screen.getByRole("complementary", { name: "Офис" })).toBeTruthy();
    finish();
    await vi.advanceTimersByTimeAsync(0);
    expect(screen.getByRole("complementary")).toBeTruthy();
  });

  test("yes_while_held_waits_for_the_save_and_a_failure_keeps_the_form_marked", async () => {
    let finish!: () => void;
    vi.stubGlobal(
      "fetch",
      vi.fn<Fetch>(async (path, init) => {
        if (path === "/api/v2/destinations/1" && init?.method === "PUT") {
          await new Promise<void>((r) => (finish = r));
          return new Response(JSON.stringify({ error: "boom" }), { status: 500 });
        }
        if (path === "/api/v2/session") return new Response(JSON.stringify({ user: "admin" }));
        if (path === "/api/v2/plan") return new Response(JSON.stringify({ items: [] }));
        if (path.startsWith("/api/v2/events")) return new Response(JSON.stringify({ events: [] }));
        if (path.endsWith("/versions")) return new Response("[]");
        return new Response(JSON.stringify(model()));
      }),
    );
    const { container } = await mountApp();
    await fireEvent.dblClick(face(container, "destination:1"));
    await fireEvent.input(within(drawer()).getByLabelText("Имя"), { target: { value: "Офис 2" } });
    await fireEvent.click(within(drawer()).getByRole("button", { name: "Сохранить" }));
    await vi.advanceTimersByTimeAsync(0);
    // The save runs and the user leaves the screen: the question waits for the request to end.
    location.hash = "#/journal";
    await vi.advanceTimersByTimeAsync(10);
    expect(screen.queryByRole("dialog", { name: "Отменить изменения?" })).toBeNull();
    expect(guard.dirty).toBe(true);
    finish();
    await vi.advanceTimersByTimeAsync(0);
    // The save failed, the form is still dirty: the user is asked, and "stay" keeps the form with the failure.
    const dialog = await screen.findByRole("dialog", { name: "Отменить изменения?" });
    await fireEvent.click(within(dialog).getByRole("button", { name: "Остаться" }));
    await vi.advanceTimersByTimeAsync(0);
    expect(guard.dirty).toBe(true);
    expect(within(drawer()).getByRole("alert")).toBeTruthy();
    expect((within(drawer()).getByLabelText("Имя") as HTMLInputElement).value).toBe("Офис 2");
    location.hash = "#/map";
  });

  test("map_link_edit_is_refused_while_the_dirty_drawer_holds_that_destination", async () => {
    vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(function (this: Element) {
      const key = (this as HTMLElement).dataset?.key;
      if (!key) return { x: 0, y: 0, left: 0, top: 0, width: 0, height: 0, right: 0, bottom: 0, toJSON() {} } as DOMRect;
      const [kind, id] = key.split(":");
      const order: Record<string, string[]> = { group: ["1", "2"], destination: ["1", "2", "3", "4", "5"], exit: ["wan1", "vpn1", "vpn2"] };
      const x = { group: 0, destination: 300, exit: 600 }[kind]!;
      const y = 40 + order[kind].indexOf(id) * 70;
      return { x, y, left: x, top: y, width: 200, height: 50, right: x + 200, bottom: y + 50, toJSON() {} } as DOMRect;
    });
    const { container } = await mountApp();
    const trash = (from: string, to: string) => container.querySelector<SVGElement>(`.link[data-from="${from}"][data-to="${to}"] .trash`)!;
    await fireEvent.dblClick(face(container, "destination:1"));
    await fireEvent.input(within(drawer()).getByLabelText("Имя"), { target: { value: "Офис 2" } });
    await vi.advanceTimersByTimeAsync(0);
    const puts = () => (fetch as unknown as ReturnType<typeof vi.fn>).mock.calls.filter((c) => String(c[0]).endsWith("/routing"));
    await fireEvent.click(trash("group:1", "destination:1"));
    await vi.advanceTimersByTimeAsync(0);
    expect(puts()).toHaveLength(0);
    expect(screen.getByText("Сначала сохраните или отмените правки в панели")).toBeTruthy();
    // Another destination is not held by the drawer.
    await fireEvent.click(trash("group:1", "destination:3"));
    await vi.advanceTimersByTimeAsync(0);
    expect(puts()).toHaveLength(1);
  });

});
