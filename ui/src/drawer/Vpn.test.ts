import { fireEvent, render, screen, within } from "@testing-library/svelte";
import { expect, test, vi } from "vitest";
import { model } from "../../tests/fixtures/model";
import { ApiError } from "../lib/server/api";
import ExitSettings from "./ExitSettings.svelte";
import VpnImport from "./VpnImport.svelte";

// Synthetic placeholders only: no real key, no real endpoint.
const WG = "[Interface]\nPrivateKey = PLACEHOLDER\nAddress = 10.0.0.2/32\n\n[Peer]\nPublicKey = PLACEHOLDER\nEndpoint = vpn.example.com:51820\nAllowedIPs = 0.0.0.0/0\n";
const OVPN = "client\ndev tun\nremote vpn.example.com 1194\n";

function fakeApi() {
  return { createVpn: vi.fn(async (_body: unknown) => {}), deleteVpn: vi.fn(async (_id: string) => {}), checkExitIp: vi.fn() };
}

function open(api = fakeApi(), onchanged: () => Promise<boolean> | void = async () => true, onclose = () => {}) {
  render(VpnImport, { model: model(), api, onchanged, onclose });
  return api;
}

const fill = (label: string, value: string) =>
  fireEvent.input(screen.getByLabelText(label), { target: { value } });
const create = () => fireEvent.click(screen.getByRole("button", { name: "Создать" }));

test("vpn_import_validates_before_sending", async () => {
  const api = open();
  // Empty name and config.
  await create();
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(screen.getByText("Имя: от 1 до 100 символов")).toBeTruthy();
  expect(screen.getByText("Добавьте конфигурацию")).toBeTruthy();

  // WireGuard needs [Interface] and [Peer].
  await fill("Имя", "Home");
  await fill("Конфигурация", "[Interface]\nPrivateKey = PLACEHOLDER\n");
  await create();
  expect(screen.getByText("В конфигурации WireGuard нужны секции [Interface] и [Peer]")).toBeTruthy();

  // A name the router already has, whatever the case.
  await fill("Имя", " backup ");
  await fill("Конфигурация", WG);
  await create();
  expect(screen.getByText("VPN с таким именем уже есть")).toBeTruthy();

  // Over 32 KiB for WireGuard.
  await fill("Имя", "Home");
  await fill("Конфигурация", WG + "#".repeat(32 * 1024));
  await create();
  expect(screen.getByText("Конфигурация WireGuard: не больше 32 КиБ")).toBeTruthy();

  // OpenVPN: `remote` and the credentials.
  await fireEvent.change(screen.getByLabelText("Тип"), { target: { value: "openvpn" } });
  await fill("Конфигурация", "client\ndev tun\n");
  await create();
  expect(screen.getByText("В конфигурации OpenVPN нужна строка remote")).toBeTruthy();
  expect(screen.getByText("Укажите логин и пароль провайдера")).toBeTruthy();

  expect(screen.queryByRole("dialog")).toBeNull();
  expect(api.createVpn).not.toHaveBeenCalled();
});

test("vpn_import_needs_confirmation", async () => {
  const onclose = vi.fn();
  const onchanged = vi.fn(async () => true);
  const api = open(fakeApi(), onchanged, onclose);
  await fill("Имя", "Home");
  await fill("Конфигурация", WG);
  await create();

  const dialog = screen.getByRole("dialog");
  expect(within(dialog).getByText("VPN будет создан на роутере сразу")).toBeTruthy();
  expect(api.createVpn).not.toHaveBeenCalled();

  // Cancel sends nothing; the form stays.
  await fireEvent.click(within(dialog).getByRole("button", { name: "Отмена" }));
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(api.createVpn).not.toHaveBeenCalled();

  await create();
  await fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Создать" }));
  expect(api.createVpn).toHaveBeenCalledWith({ kind: "wireguard", name: "Home", config: WG });
  await vi.waitFor(() => expect(onclose).toHaveBeenCalled());
  expect(onchanged).toHaveBeenCalled();
});

test("vpn_password_cleared_after_submit", async () => {
  for (const failing of [false, true]) {
    const api = fakeApi();
    if (failing) api.createVpn.mockRejectedValue(new ApiError(502, "api.server", undefined, "other", "router said no"));
    const onclose = vi.fn();
    const { unmount } = render(VpnImport, { model: model(), api, onchanged: async () => true, onclose });
    await fireEvent.change(screen.getByLabelText("Тип"), { target: { value: "openvpn" } });
    await fill("Имя", "Office");
    await fill("Конфигурация", OVPN);
    await fill("Логин провайдера", "  someone ");
    await fill("Пароль провайдера", "PLACEHOLDER-PASSWORD");
    await create();
    await fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Создать" }));
    expect(api.createVpn).toHaveBeenCalledWith({
      kind: "openvpn",
      name: "Office",
      config: OVPN,
      user: "someone",
      password: "PLACEHOLDER-PASSWORD",
    });
    if (failing) {
      await vi.waitFor(() => expect(screen.getByRole("alert")).toBeTruthy());
      expect((screen.getByLabelText("Пароль провайдера") as HTMLInputElement).value).toBe("");
      expect(onclose).not.toHaveBeenCalled();
    } else {
      await vi.waitFor(() => expect(onclose).toHaveBeenCalled());
    }
    expect(document.body.innerHTML).not.toContain("PLACEHOLDER-PASSWORD");
    unmount();
  }
});

test("enter_in_a_text_field_asks_to_create_like_the_button", async () => {
  const api = open();
  await fill("Имя", "Home");
  await fill("Конфигурация", WG);
  await fireEvent.keyDown(screen.getByLabelText("Имя"), { key: "Enter" });
  expect(screen.getByRole("dialog")).toBeTruthy();
  await fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Отмена" }));
  // OpenVPN has more text fields: Enter works in each of them.
  await fireEvent.change(screen.getByLabelText("Тип"), { target: { value: "openvpn" } });
  await fill("Конфигурация", OVPN);
  await fill("Логин провайдера", "someone");
  await fill("Пароль провайдера", "PLACEHOLDER-PASSWORD");
  await fireEvent.keyDown(screen.getByLabelText("Логин провайдера"), { key: "Enter" });
  expect(screen.getByRole("dialog")).toBeTruthy();
  await fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Отмена" }));
  // A key press that someone already handled does nothing; nor does Enter in the config (a new line).
  const config = screen.getByLabelText("Конфигурация");
  await fireEvent.keyDown(config, { key: "Enter" });
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(api.createVpn).not.toHaveBeenCalled();
});

test("enter_on_a_checkbox_or_radio_does_not_submit", async () => {
  const api = open();
  await fill("Имя", "Home");
  await fill("Конфигурация", WG);
  // The form has no such control today; one added later must not turn Enter into a create.
  const form = screen.getByLabelText("Имя").closest("form")!;
  for (const type of ["checkbox", "radio"]) {
    const input = document.createElement("input");
    input.type = type;
    form.append(input);
    await fireEvent.keyDown(input, { key: "Enter" });
    expect(screen.queryByRole("dialog"), type).toBeNull();
  }
  expect(api.createVpn).not.toHaveBeenCalled();
});

test("vpn_import_reads_a_chosen_file", async () => {
  open();
  const file = new File([WG], "home.conf", { type: "text/plain" });
  await fireEvent.change(screen.getByLabelText("Файл конфигурации"), { target: { files: [file] } });
  await vi.waitFor(() => expect((screen.getByLabelText("Конфигурация") as HTMLTextAreaElement).value).toBe(WG));
});

test("delete_vpn_in_use_lists_destinations", async () => {
  const api = fakeApi();
  api.deleteVpn.mockRejectedValue(new ApiError(409, "api.inUse", [1, 3], "in_use", "used by destinations"));
  const onclose = vi.fn();
  render(ExitSettings, { model: model(), exitId: "vpn1", api: { ...api, setExitEnabled: vi.fn(), setExitLabel: vi.fn() }, onchanged: () => {}, onclose });
  await fireEvent.click(screen.getByRole("button", { name: "Удалить VPN" }));
  const dialog = screen.getByRole("dialog");
  expect(within(dialog).getByText("VPN будет удалён с роутера сразу")).toBeTruthy();
  expect(api.deleteVpn).not.toHaveBeenCalled();
  await fireEvent.click(within(dialog).getByRole("button", { name: "Удалить VPN" }));
  expect(api.deleteVpn).toHaveBeenCalledWith("vpn1");
  const alert = await screen.findByRole("alert");
  expect(alert.textContent).toBe("Сначала уберите VPN из связей «Куда» и примените: Офис; Видео (выход выкл.)");
  expect(onclose).not.toHaveBeenCalled();
});

test("delete_vpn_closes_the_panel_after_success", async () => {
  const api = fakeApi();
  const onclose = vi.fn();
  const onchanged = vi.fn(async () => true);
  render(ExitSettings, { model: model(), exitId: "vpn2", api: { ...api, setExitEnabled: vi.fn(), setExitLabel: vi.fn() }, onchanged, onclose });
  await fireEvent.click(screen.getByRole("button", { name: "Удалить VPN" }));
  await fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Удалить VPN" }));
  await vi.waitFor(() => expect(onclose).toHaveBeenCalled());
  expect(onchanged).toHaveBeenCalled();
});

test("wan_has_no_delete", () => {
  render(ExitSettings, { model: model(), exitId: "wan1", api: { ...fakeApi(), setExitEnabled: vi.fn(), setExitLabel: vi.fn() }, onchanged: () => {}, onclose: () => {} });
  expect(screen.queryByRole("button", { name: "Удалить VPN" })).toBeNull();
});

test("openvpn_takes_up_to_64_kib_where_wireguard_stops_at_32", async () => {
  open();
  await fireEvent.change(screen.getByLabelText("Тип"), { target: { value: "openvpn" } });
  await fill("Имя", "Office");
  await fill("Логин провайдера", "someone");
  await fill("Пароль провайдера", "PLACEHOLDER-PASSWORD");
  await fill("Конфигурация", OVPN + "#".repeat(40 * 1024));
  await create();
  expect(screen.getByRole("dialog")).toBeTruthy();
  await fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Отмена" }));
  await fill("Конфигурация", OVPN + "#".repeat(64 * 1024));
  await create();
  expect(screen.getByText("Конфигурация: не больше 64 КиБ")).toBeTruthy();
});

test("a_failed_create_re_reads_the_model", async () => {
  const api = fakeApi();
  api.createVpn.mockRejectedValue(new ApiError(502, "api.server", undefined, "other", "change not confirmed"));
  const onchanged = vi.fn(async () => true);
  const onclose = vi.fn();
  open(api, onchanged, onclose);
  await fill("Имя", "Home");
  await fill("Конфигурация", WG);
  await create();
  await fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Создать" }));
  await vi.waitFor(() => expect(screen.getByRole("alert")).toBeTruthy());
  expect(onchanged).toHaveBeenCalledTimes(1);
  expect(onclose).not.toHaveBeenCalled();
});

test("a_failed_delete_re_reads_the_model", async () => {
  const api = fakeApi();
  api.deleteVpn.mockRejectedValue(new ApiError(502, "api.server", undefined, "other", "change not confirmed"));
  const onchanged = vi.fn(async () => true);
  render(ExitSettings, { model: model(), exitId: "vpn2", api: { ...api, setExitEnabled: vi.fn(), setExitLabel: vi.fn() }, onchanged, onclose: vi.fn() });
  await fireEvent.click(screen.getByRole("button", { name: "Удалить VPN" }));
  await fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Удалить VPN" }));
  await vi.waitFor(() => expect(screen.getByRole("alert")).toBeTruthy());
  expect(onchanged).toHaveBeenCalledTimes(1);
});

test("server_texts_come_with_the_unsupported_prefix", async () => {
  for (const [detail, text] of [
    ["unsupported by this router: invalid VPN profile name", "Имя: от 1 до 100 символов"],
    ["unsupported by this router: OpenVPN provider username and password are required", "Укажите логин и пароль провайдера"],
  ]) {
    const api = fakeApi();
    api.createVpn.mockRejectedValue(new ApiError(400, "api.server", undefined, "other", detail));
    const { unmount } = render(VpnImport, { model: model(), api, onchanged: async () => true, onclose: () => {} });
    await fill("Имя", "Home");
    await fill("Конфигурация", WG);
    await create();
    await fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Создать" }));
    await vi.waitFor(() => expect(screen.getByRole("alert").textContent).toBe(text));
    unmount();
  }
});

test("delete_vpn_does_not_write_a_typed_label", async () => {
  const api = fakeApi();
  const setExitLabel = vi.fn(async () => {});
  const onclose = vi.fn();
  render(ExitSettings, { model: model(), exitId: "vpn1", api: { ...api, setExitEnabled: vi.fn(), setExitLabel }, onchanged: async () => true, onclose });
  await fireEvent.input(screen.getByLabelText("Подпись"), { target: { value: "Новая" } });
  // The label goes only with «Сохранить»; the router action is its own and leaves the draft of the label alone.
  await fireEvent.click(screen.getByRole("button", { name: "Удалить VPN" }));
  await fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Удалить VPN" }));
  await vi.waitFor(() => expect(api.deleteVpn).toHaveBeenCalledWith("vpn1"));
  await vi.waitFor(() => expect(onclose).toHaveBeenCalled());
  expect(setExitLabel).not.toHaveBeenCalled();
});
