import { fireEvent, render, screen, within } from "@testing-library/svelte";
import { expect, test, vi } from "vitest";
import { model } from "../../tests/fixtures/model";
import type { Destination, ExitIpInfo } from "../lib/server/types";
import { ApiError } from "../lib/server/api";
import ExitOverview from "./ExitOverview.svelte";
import ExitSettings from "./ExitSettings.svelte";

const seen: ExitIpInfo = {
  ip: "203.0.113.50",
  country: "Netherlands",
  country_iso: "NL",
  city: "Amsterdam",
  asn_org: "Example Hosting",
  checked_at: 1_700_000_000,
};

function fakeApi() {
  return {
    saveRouting: vi.fn(async (_id: number, _body: unknown) => {}),
    setExitEnabled: vi.fn(async () => {}),
    setExitLabel: vi.fn(async () => {}),
    deleteVpn: vi.fn(async () => {}),
    checkExitIp: vi.fn(async (_id: string): Promise<ExitIpInfo> => seen),
  };
}

test("exit_toggle_lists_kill_switch_consequences", async () => {
  const api = fakeApi();
  const onchanged = vi.fn();
  render(ExitSettings, { model: model(), exitId: "vpn1", api, onchanged, onclose: () => {} });
  await fireEvent.click(screen.getByRole("checkbox", { name: "Включён" }));
  const dialog = screen.getByRole("dialog");
  expect(api.setExitEnabled).not.toHaveBeenCalled();
  expect(within(dialog).getByText(/^Офис — /).textContent).toContain("пойдёт по маршруту по умолчанию");
  expect(within(dialog).getByText(/^Сайты — /).textContent).toContain("трафик будет заблокирован");

  await fireEvent.click(within(dialog).getByRole("button", { name: "Выключить" }));
  expect(api.setExitEnabled).toHaveBeenCalledWith("vpn1", false);
  await vi.waitFor(() => expect(onchanged).toHaveBeenCalled());
  expect(screen.queryByRole("dialog")).toBeNull();
});

test("exit_toggle_lists_what_the_router_has_not_drafts", async () => {
  const m = model();
  const [office, sites, video, , all] = m.destinations;
  // Applied without Kill Switch; a draft turns it on.
  office.draft = { Upsert: { ...office.applied!, kill_switch: true } };
  // A draft moves it away; the router still sends it through this exit.
  sites.draft = { Upsert: { ...sites.applied!, exits: ["vpn2"] } };
  // A draft moves another destination here; the router does not run it here yet.
  video.draft = { Upsert: { ...video.applied!, exits: ["vpn1"] } };
  // Never applied.
  all.draft = { Upsert: { ...(all.draft as { Upsert: Destination }).Upsert, exits: ["vpn1"], kill_switch: true } };
  render(ExitSettings, { model: m, exitId: "vpn1", api: fakeApi(), onchanged: () => {}, onclose: () => {} });
  await fireEvent.click(screen.getByRole("checkbox", { name: "Включён" }));
  const dialog = screen.getByRole("dialog");

  const first = within(dialog).getByText(/^Офис — /).textContent!;
  expect(first).toContain("пойдёт по маршруту по умолчанию");
  expect(first).toContain("(есть неприменённые изменения)");
  const second = within(dialog).getByText(/^Сайты — /).textContent!;
  expect(second).toContain("трафик будет заблокирован");
  expect(second).toContain("(есть неприменённые изменения)");
  expect(within(dialog).queryByText(/Видео/)).toBeNull();
  expect(within(dialog).queryByText(/Всё/)).toBeNull();
  expect(within(dialog).getAllByRole("listitem")).toHaveLength(2);
});

test("wan_exit_has_no_toggle", () => {
  render(ExitSettings, { model: model(), exitId: "wan1", api: fakeApi(), onchanged: () => {}, onclose: () => {} });
  expect(screen.queryByRole("checkbox", { name: "Включён" })).toBeNull();
});

test("exit_label_stays_typed_until_the_new_model_arrives", async () => {
  const api = fakeApi();
  let refreshed!: (ok: boolean) => void;
  const onchanged = vi.fn(() => new Promise<boolean>((r) => (refreshed = r)));
  const { rerender } = render(ExitSettings, { model: model(), exitId: "vpn1", api, onchanged, onclose: () => {} });
  const input = screen.getByLabelText("Подпись") as HTMLInputElement;
  await fireEvent.input(input, { target: { value: "Новая" } });
  await fireEvent.click(screen.getByRole("button", { name: "Сохранить" }));
  await vi.waitFor(() => expect(onchanged).toHaveBeenCalled());
  // A poll answer read before the save still carries the old label.
  await rerender({ model: model() });
  expect(input.value).toBe("Новая");
  refreshed(false);
  await vi.waitFor(() => expect(input.disabled).toBe(false));
  await rerender({ model: model() });
  expect(input.value).toBe("Новая");
});

test("exit_toggle_cancel_sends_nothing", async () => {
  const api = fakeApi();
  const onchanged = vi.fn();
  render(ExitSettings, { model: model(), exitId: "vpn1", api, onchanged, onclose: () => {} });
  await fireEvent.click(screen.getByRole("checkbox", { name: "Включён" }));
  await fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Отмена" }));
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(api.setExitEnabled).not.toHaveBeenCalled();
  expect(onchanged).not.toHaveBeenCalled();
});

test("typed_label_survives_a_model_refresh", async () => {
  const api = fakeApi();
  const { rerender } = render(ExitSettings, { model: model(), exitId: "vpn1", api, onchanged: () => {}, onclose: () => {} });
  const input = screen.getByLabelText("Подпись") as HTMLInputElement;
  await fireEvent.input(input, { target: { value: "Новая подп" } });
  await rerender({ model: model() });
  expect(input.value).toBe("Новая подп");
});

test("disabled_destinations_are_not_listed_as_affected", async () => {
  const m = model();
  m.destinations[0].applied!.enabled = false;
  render(ExitSettings, { model: m, exitId: "vpn1", api: fakeApi(), onchanged: () => {}, onclose: () => {} });
  await fireEvent.click(screen.getByRole("checkbox", { name: "Включён" }));
  const line = within(screen.getByRole("dialog")).getByText(/^Офис — /).textContent!;
  expect(line).toContain("выключено");
  expect(line).not.toContain("заблокирован");
  expect(line).not.toContain("по умолчанию");
});

test("exit_toggle_error_shows_in_the_panel", async () => {
  const api = fakeApi();
  api.setExitEnabled.mockRejectedValue(new Error("x"));
  const onchanged = vi.fn();
  render(ExitSettings, { model: model(), exitId: "vpn1", api, onchanged, onclose: () => {} });
  const box = screen.getByRole("checkbox", { name: "Включён" }) as HTMLInputElement;
  await fireEvent.click(box);
  await fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Выключить" }));
  const alert = await screen.findByRole("alert");
  expect(alert.textContent).toBe("Не удалось выполнить действие");
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(box.checked).toBe(true);
  // the router may have switched anyway, so the model is read again
  expect(onchanged).toHaveBeenCalledTimes(1);
});

test("exit_settings_busy_blocks_a_second_request_and_save_keeps_the_focus", async () => {
  const api = fakeApi();
  let done!: () => void;
  api.setExitLabel.mockImplementation(() => new Promise<void>((r) => (done = r)));
  render(ExitSettings, { model: model(), exitId: "vpn1", api, onchanged: () => {}, onclose: () => {} });
  const input = screen.getByLabelText("Подпись") as HTMLInputElement;
  await fireEvent.input(input, { target: { value: "Новая" } });
  const save = screen.getByRole("button", { name: "Сохранить" }) as HTMLButtonElement;
  save.focus();
  await fireEvent.click(save);
  await fireEvent.click(save);
  expect(api.setExitLabel).toHaveBeenCalledTimes(1);
  // Saving: the button stays a button (busy, not disabled), so it keeps the focus and the width.
  expect(save.disabled).toBe(false);
  expect(save.getAttribute("aria-busy")).toBe("true");
  expect(document.activeElement).toBe(save);
  expect(input.disabled).toBe(true);
  expect((screen.getByRole("checkbox", { name: "Включён" }) as HTMLInputElement).disabled).toBe(true);
  done();
  await vi.waitFor(() => expect(input.disabled).toBe(false));
});

/** The overview of the VPN exit: where the public IP is shown and checked. */
function overview(m: ReturnType<typeof model>, api: ReturnType<typeof fakeApi>, onchanged: () => unknown) {
  render(ExitOverview, { model: m, exit: m.exits[1], api, onchanged, onopen: () => {} } as never);
}

/** A model whose VPN exit knows its server and, optionally, its last public IP. */
function withServer(info: ExitIpInfo | null) {
  const m = model();
  m.exits[1].server = "198.51.100.7";
  m.exits[1].ip_info = info;
  return m;
}

test("exit_overview_shows_server_and_public_ip", () => {
  overview(withServer(seen), fakeApi(), vi.fn());
  expect(screen.getByText("198.51.100.7")).toBeTruthy();
  const block = screen.getByTestId("public-ip");
  expect(block.textContent).toContain("\u{1F1F3}\u{1F1F1}");
  expect(block.textContent).toContain("203.0.113.50");
  expect(block.textContent).toContain("Netherlands");
  expect(block.textContent).toContain("Amsterdam");
  expect(block.textContent).toContain("Example Hosting");
  expect(block.textContent).toContain("проверено");
  expect(screen.queryByText(/временное правило/)).toBeNull();
});

test("ip_check_runs_at_once_and_rereads", async () => {
  const api = fakeApi();
  const onchanged = vi.fn(async () => true);
  overview(withServer(null), api, onchanged);
  await fireEvent.click(screen.getByRole("button", { name: "Проверить внешний IP" }));
  // No question first: the click starts the check.
  expect(api.checkExitIp).toHaveBeenCalledWith("vpn1");
  await vi.waitFor(() => expect(onchanged).toHaveBeenCalled());
  expect(screen.queryByRole("dialog")).toBeNull();
});

test("ip_check_button_stays_while_pending_and_says_it_is_busy", async () => {
  const api = fakeApi();
  let finish!: (info: ExitIpInfo) => void;
  api.checkExitIp.mockReturnValueOnce(new Promise<ExitIpInfo>((r) => (finish = r)));
  const onchanged = vi.fn(async () => true);
  overview(withServer(null), api, onchanged);
  await fireEvent.click(screen.getByRole("button", { name: "Проверить внешний IP" }));
  await vi.waitFor(() => expect(screen.getByRole("button", { name: "Проверить внешний IP" }).getAttribute("aria-busy")).toBe("true"));
  finish({ ip: "203.0.113.9" } as ExitIpInfo);
  await vi.waitFor(() => expect(screen.getByRole("button", { name: "Проверить внешний IP" }).getAttribute("aria-busy")).toBe("false"));
});

test("ip_check_error_is_worded_by_code", async () => {
  const api = fakeApi();
  api.checkExitIp.mockRejectedValueOnce(new ApiError(422, "unwanted", undefined, "other", "no device", "no_device"));
  const onchanged = vi.fn();
  overview(withServer(null), api, onchanged);
  await fireEvent.click(screen.getByRole("button", { name: "Проверить внешний IP" }));
  expect((await screen.findByRole("alert")).textContent).toContain("Не удалось найти UniFork среди клиентов роутера");
  expect(onchanged).not.toHaveBeenCalled();
});


// The group Overview tab: its state line and the revert of one draft.

import GroupOverview from "./GroupOverview.svelte";
import { current } from "../lib/model/model";
import type { Stored, Group } from "../lib/server/types";

const groupApi = () => ({ revertGroup: vi.fn(async () => {}) });
const mountGroup = (id: number, make?: (e: Stored<Group>) => void) => {
  const m = model();
  const entry = m.groups.find((s) => s.applied?.id === id)!;
  make?.(entry);
  const api = groupApi();
  const onchanged = vi.fn(async () => true);
  render(GroupOverview, { model: m, entry, group: current(entry)!, objectKey: `group:${id}`, api, onchanged, onopen: () => {} } as never);
  return { m, entry, api, onchanged };
};

test("group_overview_lists_each_member_on_its_line", () => {
  const macs = ["02:00:00:00:00:01", "02:00:00:00:00:02", "02:00:00:00:00:03"];
  mountGroup(1, (e) => (e.applied!.members = { Some: { networks: [], devices: macs } }));
  const row = screen.getByText("Устройства").parentElement!;
  expect([...row.querySelectorAll(".item")].map((e) => e.textContent)).toEqual(["Pixel", "Laptop", "Camera"]);
  expect(screen.getByText("Сети").parentElement!.textContent).toContain("—");
});

test("group_overview_shows_state_applied", () => {
  mountGroup(1);
  expect(screen.getByText("применено")).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Отменить изменения" })).toBeNull();
});

test("group_overview_upsert_draft_offers_undo", async () => {
  const { entry, api, onchanged } = mountGroup(1, (e) => {
    e.draft = { Upsert: { ...e.applied!, name: "Новое имя" } };
  });
  expect(screen.getByText("изменено, ждёт применения")).toBeTruthy();
  await fireEvent.click(screen.getByRole("button", { name: "Отменить изменения" }));
  expect(api.revertGroup).toHaveBeenCalledWith(1);
  await vi.waitFor(() => expect(onchanged).toHaveBeenCalled());
});

test("group_overview_delete_draft_offers_keep", async () => {
  const { api, onchanged } = mountGroup(1, (e) => {
    e.draft = "Delete";
  });
  expect(screen.getByText("удаление ждёт применения")).toBeTruthy();
  await fireEvent.click(screen.getByRole("button", { name: "Не удалять" }));
  expect(api.revertGroup).toHaveBeenCalledWith(1);
  await vi.waitFor(() => expect(onchanged).toHaveBeenCalled());
});

test("group_overview_undo_in_use_shows_the_alert", async () => {
  const { api, onchanged } = mountGroup(1, (e) => {
    // Never applied: reverting it while a destination still uses it answers 409.
    e.applied = null;
    e.draft = { Upsert: { id: 1, name: "Телефоны", members: "All" } };
  });
  api.revertGroup.mockRejectedValueOnce(new ApiError(409, "in use", [1, 3], "in_use"));
  await fireEvent.click(screen.getByRole("button", { name: "Отменить изменения" }));
  expect((await screen.findByRole("alert")).textContent).toContain("Сначала уберите группу из связей «Куда»");
  expect(onchanged).not.toHaveBeenCalled();
});
