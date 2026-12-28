import { fireEvent, render, screen, within } from "@testing-library/svelte";
import { beforeEach, expect, test, vi } from "vitest";
import { ApiError } from "../lib/server/api";
import { lang, t } from "../lib/i18n";
import { setTheme } from "../lib/prefs/prefs";
import type { Preview, RefreshSettings, RouterCheck, RouterInfo, RouterSettings } from "../lib/server/types";
import { model } from "../../tests/fixtures/model";
import { guard } from "../lib/shell/guard.svelte";
import { toasts } from "../lib/shell/toast.svelte";
import type { Section } from "../lib/shell/route.svelte";
import SettingsScreen from "./SettingsScreen.svelte";

const info = {
  kind: "unifi",
  controller: "https://192.0.2.1",
  site: "default",
  auth: "token",
  ca_pinned: true,
  capabilities: { kill_switch: true, router_domains: false, rule_order: "Undocumented", max_addresses: 500 },
  // A server that leaked a secret must not get it onto the screen.
  token: "SECRET-TOKEN-VALUE",
  password: "SECRET-PASSWORD-VALUE",
} as RouterInfo;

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

const found: Preview = {
  entries: [
    {
      value: { Net: { addr: "192.0.2.10", prefix: 32 } },
      origin: { Domain: "example.com" },
      comment: "",
      first_seen: 1,
      last_confirmed: 1,
      watch_domain: null,
    },
  ],
  dropped: [{ value: "10.0.0.5", origin: { Domain: "example.com" }, reason: "Private" }],
  errors: [],
  over_limit: false,
};

function fakeApi() {
  return {
    routerInfo: vi.fn(async () => info),
    getRouterSettings: vi.fn(async (): Promise<RouterSettings> => ({ self_device: null, detected: null })),
    saveRouterSettings: vi.fn(async (b: Pick<RouterSettings, "self_device">): Promise<RouterSettings> => ({ ...b, detected: null })),
    routerCheck: vi.fn(async (): Promise<RouterCheck> => ({ ok: true, networks: 2, exits: 3, rules: 4 })),
    refreshSettings: vi.fn(async () => settings),
    addressRefreshStatus: vi.fn(async () => ({ last_success: null, next_due: null, errors: {} })),
    refreshAddressesNow: vi.fn(async () => ({ last_success: null, next_due: null, errors: {} })),
    saveRefreshSettings: vi.fn(async (s: RefreshSettings) => s),
    previewDestination: vi.fn(async (_body: unknown) => found),
  };
}

const DEVICE = "Устройство в списке клиентов";
const picker = async () => (await screen.findByRole("combobox", { name: DEVICE })) as HTMLInputElement;
/** Opens the device list and picks the device with this MAC, or «Automatic» for "". */
async function pickDevice(mac: string) {
  await fireEvent.click(await picker());
  const options = screen.getAllByRole("option");
  const option = options.find((o) => (mac ? optionText(o).includes(mac) : optionText(o) === "Автоматически"));
  await fireEvent.click(option!);
}
/** An option as «label detail sub». */
const optionText = (o: Element) => [...o.querySelectorAll(".label, .detail, .sub")].map((e) => e.textContent).join(" ");
const listed = () => screen.getAllByRole("option").map(optionText);

async function open(api = fakeApi(), section: Section = "router") {
  render(SettingsScreen, { api, clients: model().clients, section });
  return api;
}

beforeEach(() => {
  toasts.length = 0;
  localStorage.clear();
  setTheme("system");
});

test("profile_shows_account_and_logout_form", () => {
  render(SettingsScreen, { api: fakeApi(), clients: model().clients, section: "profile", user: "admin" });
  expect(screen.getByRole("heading", { name: "Учётная запись" })).toBeTruthy();
  expect(screen.getByText("admin")).toBeTruthy();
  expect(screen.getByText("Администратор")).toBeTruthy();
  const form = screen.getByRole("button", { name: "Выйти" }).closest("form")!;
  expect(form.getAttribute("action")).toBe("/logout");
  expect(form.getAttribute("method")).toBe("post");
});

test("account_is_shown_only_in_the_profile", () => {
  for (const section of ["router", "dns", "refresh", "notifications"] as const) {
    const { unmount } = render(SettingsScreen, { api: fakeApi(), section, user: "admin" });
    expect(screen.queryByRole("heading", { name: "Учётная запись" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Выйти" })).toBeNull();
    unmount();
  }
});

test("profile_theme_options_carry_icons", async () => {
  await open(fakeApi(), "profile");
  const group = screen.getByRole("radiogroup", { name: "Тема" });
  const radios = within(group).getAllByRole("radio");
  expect(radios.map((r) => r.textContent?.trim())).toEqual(["Как в системе", "Светлая", "Тёмная"]);
  expect(radios.every((r) => r.querySelector("svg"))).toBe(true);
});

test("profile_language_is_ru_en_with_flags_in_either_language", async () => {
  await open(fakeApi(), "profile");
  const shown = () => within(screen.getByRole("radiogroup", { name: /Язык|Language/ })).getAllByRole("radio");
  expect(shown().map((r) => r.textContent?.trim())).toEqual(["RU", "EN"]);
  expect(shown().every((r) => r.querySelector("svg.flag"))).toBe(true);
  await fireEvent.click(screen.getByRole("radio", { name: "English" }));
  expect(lang.current).toBe("en");
  expect(shown().map((r) => r.textContent?.trim())).toEqual(["RU", "EN"]);
  await fireEvent.click(screen.getByRole("radio", { name: "Русский" }));
  expect(lang.current).toBe("ru");
});

test("router_tab_shows_no_secret_fields", async () => {
  const { container } = render(SettingsScreen, { api: fakeApi(), section: "router" });
  expect(await screen.findByText("https://192.0.2.1")).toBeTruthy();
  expect(screen.getByText("default")).toBeTruthy();
  expect(screen.getByText("Токен")).toBeTruthy();
  // Connection settings are read-only here; the only field picks the device.
  expect(container.querySelector("input:not([role=combobox]), textarea")).toBeNull();
  expect(document.body.textContent).not.toMatch(/SECRET/);
  expect(document.body.textContent).not.toMatch(/парол|password/i);
});

test("router_check_shows_counts_or_error", async () => {
  const api = fakeApi();
  await open(api);
  await screen.findByText("https://192.0.2.1");
  await fireEvent.click(screen.getByRole("button", { name: "Проверить связь" }));
  expect(await screen.findByText("Сетей: 2, выходов: 3, правил: 4")).toBeTruthy();

  api.routerCheck.mockResolvedValueOnce({ ok: false, error: "timeout" });
  await fireEvent.click(screen.getByRole("button", { name: "Проверить связь" }));
  expect(await screen.findByText("Нет связи: timeout")).toBeTruthy();
  expect(screen.queryByText(/Сетей/)).toBeNull();
});

test("refresh_settings_validate_bounds", async () => {
  const api = await open(fakeApi(), "refresh");
  const ttlMin = (await screen.findByLabelText(t("refresh.ttlMin"))) as HTMLInputElement;
  const save = screen.getByRole("button", { name: "Сохранить" });

  await fireEvent.input(ttlMin, { target: { value: "7200" } });
  await fireEvent.click(save);
  expect(screen.getByText(t("refresh.err.ttl"))).toBeTruthy();

  await fireEvent.input(ttlMin, { target: { value: "5" } });
  await fireEvent.input(screen.getByLabelText(t("refresh.shrink")), { target: { value: "1" } });
  await fireEvent.click(save);
  expect(screen.getByText(t("refresh.err.ratio"))).toBeTruthy();
  expect(api.saveRefreshSettings).not.toHaveBeenCalled();

  await fireEvent.input(screen.getByLabelText(t("refresh.shrink")), { target: { value: "2.5" } });
  await fireEvent.input(screen.getByLabelText(t("refresh.grow")), { target: { value: "4" } });
  await fireEvent.click(save);
  await vi.waitFor(() => expect(api.saveRefreshSettings).toHaveBeenCalledOnce());
  expect(api.saveRefreshSettings).toHaveBeenCalledWith({ ...settings, shrink: 0.4, grow: 4 });
});

test("refresh_settings_show_server_refusal_at_the_field", async () => {
  const api = fakeApi();
  api.saveRefreshSettings.mockRejectedValueOnce(new ApiError(400, "x", undefined, "other", "list_minutes: 5–1440"));
  await open(api, "refresh");
  await fireEvent.click(await screen.findByRole("button", { name: "Сохранить" }));
  const field = (await screen.findByLabelText(t("refresh.list"))).closest<HTMLElement>(".setting")!;
  expect(await within(field).findByText("Интервал списков: от 5 до 1440 минут")).toBeTruthy();
});

test("dns_resolvers_are_checked_before_sending", async () => {
  const api = await open(fakeApi(), "dns");
  const box = (await screen.findByLabelText("Резолверы по умолчанию")) as HTMLTextAreaElement;
  expect(box.value).toBe("192.0.2.53");
  await fireEvent.input(box, { target: { value: "192.0.2.53\nnot-an-ip" } });
  await fireEvent.click(screen.getByRole("button", { name: "Сохранить" }));
  expect(screen.getByText("Неверный IP-адрес: not-an-ip")).toBeTruthy();
  expect(api.saveRefreshSettings).not.toHaveBeenCalled();
  await fireEvent.input(box, { target: { value: "192.0.2.53\n2001:db8::1" } });
  await fireEvent.click(screen.getByRole("button", { name: "Сохранить" }));
  await vi.waitFor(() =>
    expect(api.saveRefreshSettings).toHaveBeenCalledWith({ ...settings, resolvers: ["192.0.2.53", "2001:db8::1"] }),
  );
});

test("dns_check_previews_without_saving", async () => {
  const api = await open(fakeApi(), "dns");
  await fireEvent.input(await screen.findByLabelText("Домен для проверки"), { target: { value: "Example.com" } });
  await fireEvent.click(screen.getByRole("button", { name: "Проверить домен" }));
  expect(await screen.findByText("192.0.2.10")).toBeTruthy();
  expect(screen.getByText(/10\.0\.0\.5/)).toBeTruthy();
  expect(screen.getByText(/частный адрес/)).toBeTruthy();
  expect(api.previewDestination).toHaveBeenCalledOnce();
  const body = api.previewDestination.mock.calls[0][0] as { kind: string; domains: string[] };
  expect(body.kind).toBe("Domains");
  expect(body.domains).toEqual(["example.com"]);
  // The fake api has no way to create a destination or save settings.
  expect(api.saveRefreshSettings).not.toHaveBeenCalled();
  expect(Object.keys(api)).not.toContain("saveDestination");
});

test("profile_switches_theme_and_language", async () => {
  await open(fakeApi(), "profile");
  await fireEvent.click(screen.getByRole("radio", { name: "Тёмная" }));
  expect(document.documentElement.getAttribute("data-theme")).toBe("dark");
  await fireEvent.click(screen.getByRole("radio", { name: "English" }));
  expect(lang.current).toBe("en");
  expect(await screen.findByRole("link", { name: "Router" })).toBeTruthy();
  expect(screen.getByRole("radio", { name: "Dark" })).toBeTruthy();
  await fireEvent.click(screen.getByRole("radio", { name: "System" }));
  expect(document.documentElement.hasAttribute("data-theme")).toBe(false);
});

test("notifications_section_is_text_only", async () => {
  await open(fakeApi(), "notifications");
  expect(screen.getByText("Появятся в следующей версии")).toBeTruthy();
  const section = screen.getByText("Появятся в следующей версии").closest("section")!;
  expect(within(section).queryByRole("button")).toBeNull();
});

test("resolver_errors_follow_the_language", async () => {
  const api = fakeApi();
  api.saveRefreshSettings.mockRejectedValueOnce(new ApiError(400, "x", undefined, "other", "не больше 5 резолверов"));
  await open(api, "dns");
  const box = (await screen.findByLabelText("Резолверы по умолчанию")) as HTMLTextAreaElement;
  await fireEvent.click(screen.getByRole("button", { name: "Сохранить" }));
  await vi.waitFor(() => expect(screen.getByText("Не больше 5 резолверов")).toBeTruthy());
  lang.set("en");
  await vi.waitFor(() => expect(screen.getByText("At most 5 resolvers")).toBeTruthy());
  lang.set("ru");

  await fireEvent.input(box, { target: { value: "not-an-ip" } });
  await fireEvent.click(screen.getByRole("button", { name: "Сохранить" }));
  expect(screen.getByText("Неверный IP-адрес: not-an-ip")).toBeTruthy();
  lang.set("en");
  await vi.waitFor(() => expect(screen.getByText(/not-an-ip/).textContent).not.toContain("Неверный"));
});

test("router_settings_pick_the_device", async () => {
  const api = fakeApi();
  api.getRouterSettings.mockResolvedValueOnce({ self_device: "02:00:00:00:00:02", detected: null });
  await open(api);
  const pick = await picker();
  await vi.waitFor(() => expect(pick.value).toBe("Laptop (192.0.2.22)"));
  await fireEvent.click(pick);
  expect(listed()[0]).toBe("Автоматически");
  const laptop = screen.getAllByRole("option").find((o) => optionText(o).startsWith("Laptop"))!;
  expect(laptop.getAttribute("aria-selected")).toBe("true");
  expect(laptop.textContent).toContain("192.0.2.22");
  expect(laptop.textContent).toContain("02:00:00:00:00:02");
  // A device without a name is listed by its MAC.
  expect(listed()).toContain("02:00:00:00:00:04 203.0.113.7");
  await fireEvent.keyDown(pick, { key: "Escape" });
  expect(screen.queryByRole("listbox")).toBeNull();
  expect(screen.getByTitle("Нужно для проверки внешнего IP.")).toBeTruthy();

  await pickDevice("02:00:00:00:00:01");
  expect(pick.value).toBe("Pixel (192.0.2.21)");
  await fireEvent.click(screen.getByRole("button", { name: "Сохранить" }));
  expect(api.saveRouterSettings).toHaveBeenCalledWith({ self_device: "02:00:00:00:00:01" });

  await pickDevice("");
  expect(pick.value).toBe("Автоматически");
  await fireEvent.click(screen.getByRole("button", { name: "Сохранить" }));
  expect(api.saveRouterSettings).toHaveBeenLastCalledWith({ self_device: null });
});

test("router_device_typing_filters_but_only_a_pick_changes_the_choice", async () => {
  const api = fakeApi();
  api.getRouterSettings.mockResolvedValueOnce({ self_device: "02:00:00:00:00:02", detected: null });
  await open(api);
  const pick = await picker();
  await vi.waitFor(() => expect(pick.value).toBe("Laptop (192.0.2.22)"));
  await fireEvent.click(pick);
  const all = listed();

  await fireEvent.input(pick, { target: { value: "cam" } });
  expect(listed()).toEqual(["Автоматически", "Camera 198.51.100.5 02:00:00:00:00:03"]);
  // A MAC matches without separators too.
  await fireEvent.input(pick, { target: { value: "020000000004" } });
  expect(listed()).toEqual(["Автоматически", "02:00:00:00:00:04 203.0.113.7"]);
  await fireEvent.input(pick, { target: { value: "nothing-here" } });
  expect(screen.getByText("Нет устройств с «nothing-here»")).toBeTruthy();
  // No match: Enter keeps the choice instead of taking «Automatic».
  await fireEvent.keyDown(pick, { key: "Enter" });
  expect(pick.getAttribute("aria-activedescendant")).toBeNull();
  await fireEvent.keyDown(pick, { key: "Escape" });
  expect(pick.value).toBe("Laptop (192.0.2.22)");
  await fireEvent.click(pick);
  await fireEvent.input(pick, { target: { value: "" } });
  expect(listed()).toEqual(all);

  // Escape drops the search and keeps the choice.
  await fireEvent.input(pick, { target: { value: "cam" } });
  await fireEvent.keyDown(pick, { key: "Escape" });
  expect(pick.value).toBe("Laptop (192.0.2.22)");
  await fireEvent.click(screen.getByRole("button", { name: "Сохранить" }));
  expect(api.saveRouterSettings).toHaveBeenCalledWith({ self_device: "02:00:00:00:00:02" });

  // Enter takes the first match, not «Automatic»; arrows move from there.
  await fireEvent.input(pick, { target: { value: "p" } });
  expect(listed().slice(1).map((o) => o.split(" ")[0])).toEqual(["Pixel", "Laptop", "Printer"]);
  await fireEvent.keyDown(pick, { key: "ArrowDown" });
  await fireEvent.keyDown(pick, { key: "Enter" });
  expect(pick.value).toBe("Laptop (192.0.2.22)");
  // The Enter that confirms an IME composition only ends the composition.
  await fireEvent.input(pick, { target: { value: "pixel" } });
  await fireEvent.keyDown(pick, { key: "Enter", isComposing: true });
  expect(pick.value).toBe("pixel");
  // Older Safari: the confirming Enter comes as keyCode 229, not composing.
  await fireEvent.keyDown(pick, { key: "Enter", keyCode: 229 });
  expect(pick.value).toBe("pixel");
  // An Escape that cancels the composition leaves the layers around alone.
  const around = vi.fn();
  window.addEventListener("keydown", around);
  await fireEvent.keyDown(pick, { key: "Escape", isComposing: true });
  window.removeEventListener("keydown", around);
  expect(around).not.toHaveBeenCalled();
  expect(screen.getByRole("listbox")).toBeTruthy();
  await fireEvent.keyDown(pick, { key: "Enter" });
  expect(pick.value).toBe("Pixel (192.0.2.21)");
  expect(screen.queryByRole("listbox")).toBeNull();

  // A key in the closed field replaces the shown choice, so the search is fresh.
  pick.setSelectionRange(pick.value.length, pick.value.length);
  await fireEvent.keyDown(pick, { key: "c" });
  expect([pick.selectionStart, pick.selectionEnd]).toEqual([0, pick.value.length]);
});

test("router_device_detected_hint", async () => {
  const api = fakeApi();
  api.getRouterSettings.mockResolvedValueOnce({
    self_device: null,
    detected: { mac: "02:00:00:00:00:01", name: "UniFork host", ip: "192.0.2.7" },
  });
  await open(api);
  const pick = await picker();
  // Nothing saved: "Automatic" is the default and the hint names the device.
  expect(pick.value).toBe("Автоматически");
  expect(screen.getByText("Определено: UniFork host (192.0.2.7)")).toBeTruthy();

  // A manual choice hides the hint; going back shows it again.
  await pickDevice("02:00:00:00:00:01");
  expect(screen.queryByText(/Определено/)).toBeNull();
  await pickDevice("");
  expect(screen.getByText("Определено: UniFork host (192.0.2.7)")).toBeTruthy();

  // Saving reloads the settings and with them the detection.
  await fireEvent.click(screen.getByRole("button", { name: "Сохранить" }));
  await vi.waitFor(() => expect(api.getRouterSettings).toHaveBeenCalledTimes(2));

  // Nothing detected: the hint asks to choose manually.
  const none = fakeApi();
  none.getRouterSettings.mockResolvedValueOnce({ self_device: null, detected: null });
  render(SettingsScreen, { api: none, clients: model().clients, section: "router" });
  expect(await screen.findByText("Не удалось определить — выберите вручную")).toBeTruthy();
});

test("router_device_saved_is_shown", async () => {
  const api = await open();
  const pick = await picker();
  await pickDevice("02:00:00:00:00:01");
  await fireEvent.click(screen.getByRole("button", { name: "Сохранить" }));
  await vi.waitFor(() => expect(toasts.map((x) => x.text)).toEqual(["Сохранено"]));
  expect(api.saveRouterSettings).toHaveBeenCalledOnce();
});

test("router_device_save_is_single", async () => {
  const api = fakeApi();
  let done!: () => void;
  api.saveRouterSettings.mockImplementationOnce(() => new Promise((r) => (done = () => r({ self_device: null, detected: null }))));
  await open(api);
  const save = (await screen.findByRole("button", { name: "Сохранить" })) as HTMLButtonElement;
  await fireEvent.click(save);
  expect(save.getAttribute("aria-busy")).toBe("true");
  await fireEvent.click(save);
  expect(api.saveRouterSettings).toHaveBeenCalledOnce();
  done();
  await vi.waitFor(() => expect(save.getAttribute("aria-busy")).toBe("false"));
});

test("late_router_settings_do_not_override_choice", async () => {
  const api = fakeApi();
  let answer!: (s: RouterSettings) => void;
  api.getRouterSettings.mockImplementationOnce(() => new Promise((r) => (answer = r)));
  await open(api);
  const pick = await picker();
  await pickDevice("02:00:00:00:00:01");
  answer({ self_device: "02:00:00:00:00:02", detected: null });
  await vi.waitFor(() => expect(api.routerInfo).toHaveBeenCalled());
  await Promise.resolve();
  expect(pick.value).toBe("Pixel (192.0.2.21)");
});

test("router_settings_load_error_is_shown", async () => {
  const api = fakeApi();
  api.getRouterSettings.mockRejectedValueOnce(new ApiError(400, "boom load", undefined, "other", "boom load"));
  await open(api);
  expect((await screen.findByText(/boom load/)).getAttribute("role")).toBe("alert");
});

test("router_settings_save_error_is_shown", async () => {
  const api = fakeApi();
  api.saveRouterSettings.mockRejectedValueOnce(new ApiError(400, "boom save", undefined, "other", "boom save"));
  await open(api);
  await fireEvent.click(await screen.findByRole("button", { name: "Сохранить" }));
  expect((await screen.findByText(/boom save/)).getAttribute("role")).toBe("alert");
  expect(toasts).toHaveLength(0);
});

test("router_device_saved_is_not_shown_for_a_changed_choice", async () => {
  const api = fakeApi();
  let done!: () => void;
  api.saveRouterSettings.mockImplementationOnce(() => new Promise((r) => (done = () => r({ self_device: null, detected: null }))));
  await open(api);
  const pick = await picker();
  await pickDevice("02:00:00:00:00:01");
  const save = screen.getByRole("button", { name: "Сохранить" }) as HTMLButtonElement;
  await fireEvent.click(save);
  await pickDevice("02:00:00:00:00:02");
  done();
  await vi.waitFor(() => expect(save.getAttribute("aria-busy")).toBe("false"));
  expect(toasts).toHaveLength(0);
});

test("guard_is_clean_after_load_and_after_a_save", async () => {
  for (const section of ["router", "dns", "refresh"] as const) {
    guard.dirty = false;
    const api = fakeApi();
    const { unmount } = render(SettingsScreen, { api, clients: model().clients, section });
    if (section === "router") await picker();
    else await screen.findByRole("button", { name: "Сохранить" });
    await vi.waitFor(() => expect(guard.dirty).toBe(false));
    // Change something, then save it.
    if (section === "router") {
      await pickDevice("02:00:00:00:00:01");
    } else if (section === "dns") {
      await fireEvent.input(screen.getByLabelText("Резолверы по умолчанию"), { target: { value: "192.0.2.77" } });
    } else {
      await fireEvent.input(screen.getByLabelText(t("refresh.ttlMin")), { target: { value: "6" } });
    }
    await vi.waitFor(() => expect(guard.dirty).toBe(true));
    await fireEvent.click(screen.getByRole("button", { name: "Сохранить" }));
    await vi.waitFor(() => expect(guard.dirty).toBe(false));
    unmount();
  }
});

test("refresh presets fill the controls and reset uses the existing save flow", async () => {
  const api = await open(fakeApi(), "refresh");
  const normal = await screen.findByRole("button", { name: t("refresh.preset.normal"), pressed: true });
  const frequent = screen.getByRole("button", { name: t("refresh.preset.frequent") });
  const list = screen.getByLabelText<HTMLInputElement>(t("refresh.list"));
  expect(frequent.getAttribute("aria-pressed")).toBe("false");
  await fireEvent.click(frequent);
  expect(frequent.getAttribute("aria-pressed")).toBe("true");
  expect(list.value).toBe("15");
  await fireEvent.input(list, { target: { value: "30" } });
  expect(screen.getByText(t("refresh.preset.custom")).getAttribute("aria-current")).toBe("true");
  await fireEvent.click(screen.getByRole("button", { name: t("refresh.reset") }));
  expect(normal.getAttribute("aria-pressed")).toBe("true");
  expect(list.value).toBe("60");
  expect(api.saveRefreshSettings).not.toHaveBeenCalled();
  await fireEvent.click(screen.getByRole("button", { name: t("settings.save") }));
  expect(api.saveRefreshSettings).toHaveBeenCalledWith(settings);
});
