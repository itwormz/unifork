import { fireEvent, render, screen, within } from "@testing-library/svelte";
import { tick } from "svelte";
import { expect, test, vi } from "vitest";
import { model } from "../../tests/fixtures/model";
import { ApiError } from "../lib/server/api";
import { lang } from "../lib/i18n";
import type { ApplyItemView, Preview, RefreshView, VersionDetail, VersionSummary } from "../lib/server/types";
import DestinationSettings from "./DestinationSettings.svelte";
import GroupSettings from "./GroupSettings.svelte";

function fakeApi() {
  return {
    saveGroup: vi.fn(async () => 1),
    saveDestination: vi.fn(async () => 1),
    saveRouting: vi.fn(async () => {}),
    remove: vi.fn(async () => {}),
    destinationVersions: vi.fn(
      async (_id: number): Promise<VersionSummary[]> => [
        { id: 2, created_at: 1, status: "Current", count: 3, added: 0, removed: 0 },
        { id: 1, created_at: 0, status: "Previous", count: 9, added: 0, removed: 0 },
      ],
    ),
    refreshDestination: vi.fn(
      async (_id: number): Promise<RefreshView> => ({ outcome: "unchanged", version: null, reason: null, sync: null }),
    ),
    destinationVersion: vi.fn(async (_id: number, _vid: number): Promise<VersionDetail> => {
      throw new Error("not used");
    }),
    acceptVersion: vi.fn(async (_id: number, _vid: number): Promise<ApplyItemView[]> => []),
    previewDestination: vi.fn(async (): Promise<Preview> => ({ entries: [], dropped: [], errors: [], over_limit: false })),
  };
}

/** The text of every alert on the screen: field errors, footer errors. */
const alerts = () => screen.queryAllByRole("alert").map((a) => a.textContent).join(" | ");
const props = <T extends object>(extra: T) => ({ model: model(), onchanged: () => {}, onclose: () => {}, ...extra });

test("group_requires_selection", async () => {
  const api = fakeApi();
  render(GroupSettings, props({ groupId: null, api }));
  await fireEvent.input(screen.getByLabelText("Имя"), { target: { value: "Гости" } });
  await fireEvent.click(screen.getByRole("button", { name: "Сохранить" }));
  expect(screen.getByRole("alert").textContent).toContain("Нужна хотя бы одна сеть или устройство");
  expect(api.saveGroup).not.toHaveBeenCalled();

  await fireEvent.click(screen.getByRole("checkbox", { name: /LAN/ }));
  await fireEvent.click(screen.getByRole("button", { name: "Сохранить" }));
  expect(api.saveGroup).toHaveBeenCalledWith(null, { name: "Гости", networks: ["lan"], devices: [] });
});

test("group_form_keeps_edits_until_the_new_model_arrives", async () => {
  const api = fakeApi();
  let refreshed!: (ok: boolean) => void;
  const onchanged = vi.fn(() => new Promise<boolean>((r) => (refreshed = r)));
  const { rerender } = render(GroupSettings, props({ groupId: 1, api, onchanged }));
  const input = screen.getByLabelText("Имя") as HTMLInputElement;
  const save = screen.getByRole("button", { name: "Сохранить" });
  await fireEvent.input(input, { target: { value: "Планшеты" } });
  await fireEvent.click(save);
  await vi.waitFor(() => expect(onchanged).toHaveBeenCalledTimes(1));
  // A poll answer read before the save still has the old name.
  await rerender({ model: model() });
  expect(input.value).toBe("Планшеты");

  // The re-read failed: the form keeps the edit, so the next save cannot undo the draft.
  refreshed(false);
  await vi.waitFor(() => expect(input.disabled).toBe(false));
  await rerender({ model: model() });
  expect(input.value).toBe("Планшеты");

  // Once the new model arrives, the form follows the model again.
  await fireEvent.click(save);
  await vi.waitFor(() => expect(onchanged).toHaveBeenCalledTimes(2));
  const next = model();
  next.groups[0].draft = { Upsert: { ...next.groups[0].applied!, name: "Планшеты" } };
  await rerender({ model: next });
  refreshed(true);
  await vi.waitFor(() => expect(input.disabled).toBe(false));
  const later = model();
  later.groups[0].draft = { Upsert: { ...later.groups[0].applied!, name: "Из другой вкладки" } };
  await rerender({ model: later });
  expect(input.value).toBe("Из другой вкладки");
});

test("group_edit_lists_affected_destinations", () => {
  render(GroupSettings, props({ groupId: 1, api: fakeApi() }));
  const note = screen.getByTestId("affected");
  expect(note.textContent).toBe("Используется в 3 «Куда»: Офис; Видео (выход выкл.); Всё. Правка меняет их все.");
});

test("destination_everything_needs_explicit_choice", async () => {
  const api = fakeApi();
  render(DestinationSettings, props({ destinationId: null, api }));
  expect((screen.getByLabelText("Тип") as HTMLSelectElement).value).not.toBe("Everything");
  await fireEvent.input(screen.getByLabelText("Имя"), { target: { value: "Всё" } });
  await fireEvent.change(screen.getByLabelText("Тип"), { target: { value: "Everything" } });
  expect(screen.getByText(/весь трафик группы пойдёт через выход/)).toBeTruthy();
  const save = screen.getByRole("button", { name: "Сохранить" }) as HTMLButtonElement;
  expect(save.disabled).toBe(true);
  await fireEvent.click(screen.getByRole("checkbox", { name: /Понимаю/ }));
  expect(save.disabled).toBe(false);
  await fireEvent.click(save);
  expect(api.saveDestination).toHaveBeenCalledWith(null, expect.objectContaining({ name: "Всё", kind: "Everything", addresses: [] }));
});

test("destination_invalid_ip_shows_field_error", async () => {
  const api = fakeApi();
  render(DestinationSettings, props({ destinationId: null, api }));
  await fireEvent.input(screen.getByLabelText("Имя"), { target: { value: "Сервер" } });
  await fireEvent.change(screen.getByLabelText("Тип"), { target: { value: "Addresses" } });
  await fireEvent.input(screen.getByLabelText("Значения"), { target: { value: "192.0.2.1\n300.1.1.1" } });
  await fireEvent.click(screen.getByRole("button", { name: "Сохранить" }));
  expect(alerts()).toContain("300.1.1.1");
  expect(api.saveDestination).not.toHaveBeenCalled();

  // The server's refusal lands at the same field.
  api.saveDestination.mockRejectedValueOnce(new ApiError(422, "Не удалось сохранить: invalid IP range", undefined, "other", "invalid IP range"));
  await fireEvent.input(screen.getByLabelText("Значения"), { target: { value: "192.0.2.1-192.0.2.9" } });
  await fireEvent.click(screen.getByRole("button", { name: "Сохранить" }));
  await vi.waitFor(() => expect(alerts()).toContain("Неверный диапазон адресов"));
});

test("refresh_now_reports_held_reason", async () => {
  const api = fakeApi();
  api.refreshDestination.mockResolvedValueOnce({ outcome: "held", version: 7, reason: "адресов стало вдвое больше", sync: null });
  const onchanged = vi.fn();
  render(DestinationSettings, props({ destinationId: 3, api, onchanged }));
  const block = screen.getByTestId("addresses");
  await vi.waitFor(() => expect(within(block).getByText("Найдено: 3")).toBeTruthy());
  await fireEvent.click(within(block).getByRole("button", { name: "Обновить сейчас" }));
  await vi.waitFor(() => expect(screen.getByTestId("refresh-result").textContent).toBe("ждёт подтверждения: адресов стало вдвое больше"));
  expect(api.refreshDestination).toHaveBeenCalledWith(3);
  expect(api.destinationVersions).toHaveBeenCalledTimes(2);
  expect(onchanged).toHaveBeenCalled();
});

test("delete_in_use_shows_destinations", async () => {
  const api = fakeApi();
  api.remove.mockRejectedValueOnce(new ApiError(409, "Используется в «Куда»: 1, 3", [1, 3], "in_use"));
  const onclose = vi.fn();
  render(GroupSettings, props({ groupId: 1, api, onclose }));
  await fireEvent.click(screen.getByRole("button", { name: "Удалить" }));
  await fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Удалить" }));
  await vi.waitFor(() => expect(screen.getByRole("alert").textContent).toContain("Сначала уберите группу из связей «Куда»"));
  expect(screen.getByRole("alert").textContent).toContain("Офис; Видео (выход выкл.)");
  expect(api.remove).toHaveBeenCalledWith("groups", 1);
  expect(onclose).not.toHaveBeenCalled();
});

test("rename_keeps_stored_addresses", async () => {
  const api = fakeApi();
  render(DestinationSettings, props({ destinationId: 3, api }));
  expect(screen.getByText("203.0.113.9")).toBeTruthy();
  expect(screen.getByText("вручную")).toBeTruthy();
  await fireEvent.input(screen.getByLabelText("Имя"), { target: { value: "Видео 2" } });
  await fireEvent.click(screen.getByRole("button", { name: "Сохранить" }));
  expect(api.saveDestination).toHaveBeenCalledWith(
    3,
    expect.objectContaining({ name: "Видео 2", addresses: [{ value: "203.0.113.9", comment: "вручную" }] }),
  );
});

test("removed_stored_address_is_left_out", async () => {
  const api = fakeApi();
  render(DestinationSettings, props({ destinationId: 3, api }));
  await fireEvent.click(screen.getByRole("button", { name: "убрать" }));
  await fireEvent.click(screen.getByRole("button", { name: "Сохранить" }));
  expect(api.saveDestination).toHaveBeenCalledWith(3, expect.objectContaining({ addresses: [] }));
});

test("refresh_error_shows_in_the_addresses_block", async () => {
  const api = fakeApi();
  api.refreshDestination.mockRejectedValueOnce(new ApiError(0, "Нет связи с роутером"));
  render(DestinationSettings, props({ destinationId: 3, api }));
  await fireEvent.click(screen.getByRole("button", { name: "Обновить сейчас" }));
  await vi.waitFor(() => expect(within(screen.getByTestId("addresses")).getByRole("alert").textContent).toBe("Нет связи с роутером"));
});

test("language_switch_keeps_typed_input", async () => {
  render(GroupSettings, props({ groupId: null, api: fakeApi() }));
  const input = screen.getByLabelText("Имя") as HTMLInputElement;
  await fireEvent.input(input, { target: { value: "Гости" } });
  await fireEvent.click(screen.getByRole("button", { name: "Сохранить" }));
  expect(screen.getByRole("alert").textContent).toContain("Нужна хотя бы одна сеть или устройство");

  lang.set("en");
  await tick();
  // Same input element, typed text intact; every text around it switched.
  expect(screen.getByLabelText("Name")).toBe(input);
  expect(input.value).toBe("Гости");
  expect(screen.getByRole("button", { name: "Save" })).toBeTruthy();
  expect(screen.getByRole("alert").textContent).toContain("Pick at least one network or device");

  lang.set("ru");
  await tick();
  expect(screen.getByLabelText("Имя")).toBe(input);
  expect(input.value).toBe("Гости");
});

test("device_in_selected_network_is_disabled", async () => {
  render(GroupSettings, props({ groupId: null, api: fakeApi() }));
  const lan = screen.getByRole("button", { name: /LAN/ });
  expect(lan.getAttribute("aria-expanded")).toBe("false");
  expect(screen.queryByRole("checkbox", { name: /Pixel/ })).toBeNull();
  await fireEvent.click(lan);
  expect(lan.getAttribute("aria-expanded")).toBe("true");
  const pixel = screen.getByRole("checkbox", { name: /Pixel/ }) as HTMLInputElement;
  expect(pixel.disabled).toBe(false);
  await fireEvent.click(screen.getByRole("checkbox", { name: /LAN/ }));
  expect(pixel.disabled).toBe(true);
  expect(screen.getAllByText("входит в сеть").length).toBe(2);
});

test("adding_device_saves_its_mac", async () => {
  const api = fakeApi();
  render(GroupSettings, props({ groupId: null, api }));
  await fireEvent.input(screen.getByLabelText("Имя"), { target: { value: "Камеры" } });
  // Searching opens the matching network and hides the rest.
  await fireEvent.input(screen.getByRole("searchbox"), { target: { value: "198.51.100.5" } });
  expect(screen.queryByRole("button", { name: /LAN/ })).toBeNull();
  await fireEvent.click(screen.getByRole("checkbox", { name: /Camera/ }));
  await fireEvent.click(screen.getByRole("button", { name: "Сохранить" }));
  expect(api.saveGroup).toHaveBeenCalledWith(null, { name: "Камеры", networks: [], devices: ["02:00:00:00:00:03"] });
});

test("unknown_member_device_stays_listed", async () => {
  const api = fakeApi();
  const m = model();
  m.groups[0].applied = { id: 1, name: "Телефоны", members: { Some: { networks: [], devices: ["02:00:00:00:00:99"] } } };
  render(GroupSettings, { model: m, groupId: 1, api, onchanged: () => {}, onclose: () => {} });
  expect(screen.getByText("02:00:00:00:00:99")).toBeTruthy();
  await fireEvent.click(screen.getByRole("button", { name: "убрать" }));
  await fireEvent.click(screen.getByRole("button", { name: "Сохранить" }));
  expect(screen.getByRole("alert").textContent).toContain("Нужна хотя бы одна сеть или устройство");
  expect(api.saveGroup).not.toHaveBeenCalled();
});

test("name_and_selection_errors_show_together", async () => {
  render(GroupSettings, props({ groupId: null, api: fakeApi() }));
  await fireEvent.click(screen.getByRole("button", { name: "Сохранить" }));
  expect(screen.getAllByRole("alert").length).toBe(2);
});

test("refresh_error_follows_the_language", async () => {
  const api = fakeApi();
  render(DestinationSettings, props({ destinationId: 3, api }));
  const block = screen.getByTestId("addresses");
  api.refreshDestination.mockRejectedValueOnce(new Error("x"));
  await fireEvent.click(within(block).getByRole("button", { name: "Обновить сейчас" }));
  await vi.waitFor(() => expect(within(block).getByRole("alert").textContent).toBe("Не удалось выполнить действие"));

  lang.set("en");
  await tick();
  expect(within(block).getByRole("alert").textContent).toBe("The action failed");
});

test("held_outcome_follows_the_language", async () => {
  const api = fakeApi();
  api.refreshDestination.mockResolvedValueOnce({
    outcome: "held",
    version: 7,
    reason: "пустой набор адресов",
    codes: [{ code: "held_empty", params: {} }],
    sync: null,
  });
  render(DestinationSettings, props({ destinationId: 3, api }));
  await fireEvent.click(within(screen.getByTestId("addresses")).getByRole("button", { name: "Обновить сейчас" }));
  await vi.waitFor(() => expect(screen.getByTestId("refresh-result").textContent).toBe("ждёт подтверждения: пустой набор адресов"));
  lang.set("en");
  await tick();
  expect(screen.getByTestId("refresh-result").textContent).toBe("awaiting confirmation: the new address set is empty");
});

test("missing_destination_says_so_in_english", async () => {
  lang.set("en");
  render(DestinationSettings, props({ destinationId: 99, api: fakeApi() }));
  expect(screen.getByText("Not found.")).toBeTruthy();
});
