import { fireEvent, render, screen, within } from "@testing-library/svelte";
import { tick } from "svelte";
import { expect, test, vi } from "vitest";
import { lang } from "../lib/i18n";
import { model } from "../../tests/fixtures/model";
import { overlapping } from "../../tests/fixtures/overlap";
import { item } from "../../tests/fixtures/plan";
import { ApiError } from "../lib/server/api";
import type { ApplyItemView, PlanItemView } from "../lib/server/types";
import Changes from "./Changes.svelte";

function fakeApi(plan: PlanItemView[], results: ApplyItemView[] = []) {
  return {
    getPlan: vi.fn(async () => plan),
    apply: vi.fn(async (_confirmed: string[]) => results),
    discard: vi.fn(async () => {}),
    revertGroup: vi.fn(async () => {}),
    revertDestination: vi.fn(async () => {}),
  };
}

const create = item({
  id: "destination:1",
  action: "create",
  title: "Создать правило «Офис»",
  destinations: [1],
  addresses: 3,
  kill_switch: true,
});
const update = item({
  id: "destination:2",
  action: "update",
  title: "Обновить правило «Сайты»",
  destinations: [2],
  addresses: 2,
  kill_switch: false,
});
const deletion = item({
  id: "destination:3",
  action: "delete",
  title: "Удалить правило «Старое»",
  rule_name: "Старое",
  destinations: [3],
  blocked: "нужно подтверждение удаления",
  needs_confirmation: true,
});
const group = item({ id: "group:1", action: "local", title: "Группа «Телефоны» (только UniFork)", writes_router: false });

async function open(api: ReturnType<typeof fakeApi>, onchanged = vi.fn()) {
  render(Changes, { model: model(), api, onchanged });
  await vi.waitFor(() => expect(api.getPlan).toHaveBeenCalled());
  await vi.waitFor(() => expect(screen.queryByText("Читаем план…")).toBeNull());
  return onchanged;
}

test("queue_warns_about_an_overlap_of_a_destination_item", async () => {
  const api = fakeApi([create, update]);
  render(Changes, { model: overlapping(), api, onchanged: vi.fn() });
  await vi.waitFor(() => expect(screen.queryByText("Читаем план…")).toBeNull());
  const row = screen.getByText("Куда «Офис»").closest("li")!;
  expect(within(row).getByText(/Пересечётся с «Видео»: трафик Laptop к video.example.com, вероятно, пойдёт сюда/)).toBeTruthy();
  const other = screen.getByText("Куда «Сайты»").closest("li")!;
  expect(within(other).queryByText(/Пересечётся/)).toBeNull();
});

test("queue_lists_items_with_summary", async () => {
  const api = fakeApi([create, update, group]);
  await open(api);
  expect(screen.getByText("В роутер: 2 правила (5 записей)")).toBeTruthy();
  expect(screen.getByText("Только в UniFork: 1")).toBeTruthy();
  const row = screen.getByText("Куда «Офис»").closest("li")!;
  expect(within(row).getByText("Создать")).toBeTruthy();
  expect(within(row).getByText("Куда «Офис»")).toBeTruthy();
  expect(within(row).getByText("при падении выхода трафик блокируется")).toBeTruthy();
  const other = screen.getByText("Куда «Сайты»").closest("li")!;
  expect(within(other).getByText("Изменить")).toBeTruthy();
  expect(within(other).queryByText("при падении выхода трафик блокируется")).toBeNull();
});

test("delete_needs_explicit_confirmation", async () => {
  const api = fakeApi([deletion], [{ id: "destination:3", result: "applied", reason: null }]);
  await open(api);
  const row = screen.getByText("Правило «Старое»").closest("li")!;
  expect(within(row).getByText("нужно подтверждение")).toBeTruthy();
  // A delete is titled by its rule, so its destination is named under it.
  expect(within(row).getByText("Видео (выход выкл.)")).toBeTruthy();
  const apply = screen.getByRole("button", { name: "Применить" }) as HTMLButtonElement;
  expect(apply.disabled).toBe(true);

  await fireEvent.click(within(row).getByRole("checkbox", { name: "Подтверждаю удаление правила" }));
  expect(apply.disabled).toBe(false);
  await fireEvent.click(apply);
  expect(api.apply).toHaveBeenCalledWith(["destination:3"]);
});

test("unconfirmed_delete_is_left_out", async () => {
  const api = fakeApi([create, deletion], [
    { id: "destination:1", result: "applied", reason: null },
    { id: "destination:3", result: "skipped", reason: "нужно подтверждение удаления" },
  ]);
  await open(api);
  await fireEvent.click(screen.getByRole("button", { name: "Применить" }));
  expect(api.apply).toHaveBeenCalledWith([]);
});

test("queue_shows_partial_result", async () => {
  const api = fakeApi(
    [create, update, group],
    [
      { id: "destination:1", result: "conflict", reason: "правило изменили в UniFi после показа плана — перечитайте план" },
      { id: "destination:2", result: "failed", reason: "router rejected the change: bad field" },
      { id: "group:1", result: "applied", reason: null },
    ],
  );
  const onchanged = await open(api);
  await fireEvent.click(screen.getByRole("button", { name: "Применить" }));
  await vi.waitFor(() => expect(onchanged).toHaveBeenCalled());

  const first = screen.getByText("Куда «Офис»").closest("li")!;
  expect(within(first).getByText("Конфликт")).toBeTruthy();
  const second = screen.getByText("Куда «Сайты»").closest("li")!;
  expect(within(second).getByText("Ошибка")).toBeTruthy();
  expect(within(second).getByText("роутер отклонил изменение: bad field")).toBeTruthy();
  const third = screen.getByText("Группа «Телефоны»").closest("li")!;
  expect(within(third).getByText("Применено")).toBeTruthy();
  // The TopBar counter is the remainder; the panel shows no second number.
  expect(screen.queryByText(/Осталось/)).toBeNull();
  expect(screen.getByText("Правило изменили в UniFi. Перечитайте план")).toBeTruthy();

  api.getPlan.mockResolvedValueOnce([create, update]);
  await fireEvent.click(screen.getByRole("button", { name: "Перечитать план" }));
  await vi.waitFor(() => expect(api.getPlan).toHaveBeenCalledTimes(2));
  await vi.waitFor(() => expect(screen.queryByText("Конфликт")).toBeNull());
  expect(screen.queryByText("Группа «Телефоны» (только UniFork)")).toBeNull();
});

test("results_outside_the_shown_plan_are_listed", async () => {
  // Another tab added drafts after this plan was read; the server applied them too.
  const api = fakeApi(
    [create],
    [
      { id: "destination:1", result: "applied", reason: null },
      { id: "destination:2", result: "failed", reason: "router rejected the change: bad field" },
      { id: "group:2", result: "applied", reason: null },
      { id: "destination:9", result: "skipped", reason: "нужно подтверждение удаления" },
    ],
  );
  const onchanged = await open(api);
  await fireEvent.click(screen.getByRole("button", { name: "Применить" }));
  await vi.waitFor(() => expect(onchanged).toHaveBeenCalled());

  const extra = screen.getByRole("region", { name: "Также применено:" });
  const rows = within(extra).getAllByRole("listitem");
  expect(rows).toHaveLength(3);
  expect(within(rows[0]).getByText("Куда «Сайты»")).toBeTruthy();
  expect(within(rows[0]).getByText("Ошибка")).toBeTruthy();
  expect(within(rows[0]).getByText("роутер отклонил изменение: bad field")).toBeTruthy();
  expect(within(rows[1]).getByText("Группа «Все устройства»")).toBeTruthy();
  expect(within(rows[1]).getByText("Применено")).toBeTruthy();
  expect(within(rows[2]).getByText("destination:9")).toBeTruthy();
  expect(within(rows[2]).getByText("Пропущено")).toBeTruthy();
  expect(within(extra).queryByText("Куда «Офис»")).toBeNull();
});

test("no_extra_results_section_when_all_were_shown", async () => {
  const api = fakeApi([create], [{ id: "destination:1", result: "applied", reason: null }]);
  const onchanged = await open(api);
  await fireEvent.click(screen.getByRole("button", { name: "Применить" }));
  await vi.waitFor(() => expect(onchanged).toHaveBeenCalled());
  expect(screen.queryByText("Также применено:")).toBeNull();
});

test("discard_409_lists_destinations", async () => {
  const api = fakeApi([create, update]);
  api.discard.mockRejectedValueOnce(new ApiError(409, "Роутер уже несёт часть изменений: 1, 2", [1, 2], "diverged"));
  const onchanged = await open(api);
  await fireEvent.click(screen.getByRole("button", { name: "Сбросить черновики" }));
  expect(api.discard).not.toHaveBeenCalled();
  await fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Сбросить" }));
  expect(api.discard).toHaveBeenCalled();
  const alert = await screen.findByRole("alert");
  expect(alert.textContent).toBe("Черновики не сброшены: роутер уже работает по ним — Офис; Сайты. Их применили из другого UniFork, или прошлое применение прервалось. Примените их: UniFork только запишет у себя то, что уже есть на роутере.");
  expect(onchanged).not.toHaveBeenCalled();
});

test("discard_rereads_model_and_plan", async () => {
  const api = fakeApi([create]);
  const onchanged = await open(api);
  api.getPlan.mockResolvedValueOnce([]);
  await fireEvent.click(screen.getByRole("button", { name: "Сбросить черновики" }));
  await fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Сбросить" }));
  await vi.waitFor(() => expect(onchanged).toHaveBeenCalled());
  await screen.findByText("Очередь пуста");
});

test("apply_disabled_when_all_blocked", async () => {
  const api = fakeApi([
    item({ id: "destination:1", title: "Создать правило «Офис»", destinations: [1], blocked: "адреса ещё не получены" }),
    item({ id: "destination:2", title: "Создать правило «Сайты»", destinations: [2], blocked: "выход недоступен" }),
  ]);
  await open(api);
  expect((screen.getByRole("button", { name: "Применить" }) as HTMLButtonElement).disabled).toBe(true);
  expect(screen.getByText("адреса ещё не получены")).toBeTruthy();
  expect(screen.getByText("выход недоступен")).toBeTruthy();
  expect(screen.getByText("Не применится: 2")).toBeTruthy();
});

test("failed_apply_locks_until_reread", async () => {
  const api = fakeApi([create]);
  api.apply.mockRejectedValueOnce(new ApiError(0, "Нет связи с роутером"));
  const onchanged = await open(api);
  const apply = screen.getByRole("button", { name: "Применить" }) as HTMLButtonElement;
  await fireEvent.click(apply);
  expect((await screen.findByRole("alert")).textContent).toBe("Нет связи с роутером");
  // The server may have used the plan up: re-read the model, and the plan before another apply.
  expect(onchanged).toHaveBeenCalled();
  expect(apply.disabled).toBe(true);
  await fireEvent.click(screen.getByRole("button", { name: "Перечитать план" }));
  await vi.waitFor(() => expect(api.getPlan).toHaveBeenCalledTimes(2));
  await vi.waitFor(() => expect(apply.disabled).toBe(false));
  expect(screen.queryByRole("alert")).toBeNull();
});

test("summary_follows_the_delete_checkbox", async () => {
  const api = fakeApi([create, deletion]);
  await open(api);
  expect(screen.getByText("В роутер: 1 правило (3 записи)")).toBeTruthy();
  expect(screen.getByText("Ждут подтверждения: 1")).toBeTruthy();
  await fireEvent.click(screen.getByRole("checkbox", { name: "Подтверждаю удаление правила" }));
  expect(screen.getByText("В роутер: 2 правила (3 записи)")).toBeTruthy();
  expect(screen.queryByText("Ждут подтверждения: 1")).toBeNull();
});

test("discard_works_when_the_plan_read_fails", async () => {
  const api = fakeApi([]);
  api.getPlan.mockRejectedValueOnce(new ApiError(503, "Нет связи с роутером"));
  render(Changes, { model: model(), api, onchanged: vi.fn() });
  await screen.findByRole("alert");
  const discard = screen.getByRole("button", { name: "Сбросить черновики" }) as HTMLButtonElement;
  expect(discard.disabled).toBe(false);
  await fireEvent.click(discard);
  await fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Сбросить" }));
  expect(api.discard).toHaveBeenCalled();
});

test("discard_is_disabled_without_drafts", async () => {
  const api = fakeApi([]);
  render(Changes, { model: { ...model(), pending: 0 }, api, onchanged: vi.fn() });
  await screen.findByText("Очередь пуста");
  expect((screen.getByRole("button", { name: "Сбросить черновики" }) as HTMLButtonElement).disabled).toBe(true);
});

test("queue_error_follows_the_language", async () => {
  const api = fakeApi([create]);
  api.discard.mockRejectedValueOnce(new ApiError(409, "x", [1, 42], "diverged"));
  await open(api);
  await fireEvent.click(screen.getByRole("button", { name: "Сбросить черновики" }));
  await fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Сбросить" }));
  await vi.waitFor(() => expect(screen.getByRole("alert").textContent).toContain("уже работает по ним — Офис; №42."));
  lang.set("en");
  await tick();
  expect(screen.getByRole("alert").textContent).toContain("the router already runs them — Офис; #42.");
});

test("rule_name_and_recreate_are_shown_in_both_languages", async () => {
  const recreated = item({
    id: "destination:1",
    title: "Создать правило «Офис (2)» заново: на роутере его нет",
    destinations: [1],
    rule_name: "Офис (2)",
    recreate: true,
  });
  await open(fakeApi([recreated, update]));
  const row = screen.getByText("Куда «Офис»").closest("li")!;
  expect(within(row).getByText("правило «Офис (2)»")).toBeTruthy();
  expect(within(row).getByText("правила нет на роутере — будет создано заново")).toBeTruthy();
  const other = screen.getByText("Куда «Сайты»").closest("li")!;
  expect(within(other).queryByText(/правила нет/)).toBeNull();

  lang.set("en");
  await tick();
  expect(within(row).getByText("rule “Офис (2)”")).toBeTruthy();
  expect(within(row).getByText("the rule is missing on the router — it will be created again")).toBeTruthy();
});

test("discard_button_shrinks_with_an_ellipsis_and_keeps_its_full_text", async () => {
  const api = fakeApi([create]);
  await open(api);
  const discard = screen.getByRole("button", { name: "Сбросить черновики" });
  // In a narrow footer it gives way, so «Применить» never moves or overflows.
  expect(discard.getAttribute("title")).toBe("Сбросить черновики");
  expect(discard.classList.contains("shrink")).toBe(true);
  expect(screen.getByRole("button", { name: "Применить" }).classList.contains("shrink")).toBe(false);
});

// Reverting one object's draft from the plan list.

const revertButton = (row: HTMLElement) =>
  within(row).getByRole("button", { name: /^Отменить изменения/ }) as HTMLButtonElement;

test("item_revert_drops_the_draft_and_reads_plan_again", async () => {
  const api = fakeApi([create, group]);
  const onchanged = await open(api);

  await fireEvent.click(revertButton(screen.getByText("Куда «Офис»").closest("li")!));
  expect(api.revertDestination).toHaveBeenCalledWith(1);
  expect(api.revertGroup).not.toHaveBeenCalled();
  await vi.waitFor(() => expect(onchanged).toHaveBeenCalled());
  await vi.waitFor(() => expect(api.getPlan).toHaveBeenCalledTimes(2));

  await fireEvent.click(revertButton(screen.getByText("Группа «Телефоны»").closest("li")!));
  expect(api.revertGroup).toHaveBeenCalledWith(1);
  await vi.waitFor(() => expect(api.getPlan).toHaveBeenCalledTimes(3));
});

test("item_revert_aria_names_the_object", async () => {
  const api = fakeApi([create]);
  await open(api);
  const row = screen.getByText("Куда «Офис»").closest("li")!;
  expect(revertButton(row).getAttribute("aria-label")).toBe("Отменить изменения «Куда «Офис»»");
});

test("item_buttons_wait_while_one_revert_runs", async () => {
  const api = fakeApi([create, update]);
  let release!: () => void;
  api.revertDestination.mockImplementationOnce(() => new Promise<void>((r) => (release = r)));
  await open(api);

  await fireEvent.click(revertButton(screen.getByText("Куда «Офис»").closest("li")!));
  expect(revertButton(screen.getByText("Куда «Офис»").closest("li")!).disabled).toBe(true);
  expect(revertButton(screen.getByText("Куда «Сайты»").closest("li")!).disabled).toBe(true);
  expect((screen.getByRole("button", { name: "Применить" }) as HTMLButtonElement).disabled).toBe(true);

  release();
  await vi.waitFor(() => expect((screen.getByRole("button", { name: "Применить" }) as HTMLButtonElement).disabled).toBe(false));
  expect(revertButton(screen.getByText("Куда «Офис»").closest("li")!).disabled).toBe(false);
});

test("item_revert_failure_shows_the_alert", async () => {
  const api = fakeApi([group]);
  api.revertGroup.mockRejectedValueOnce(new ApiError(409, "Используется в «Куда»: 1", [1], "in_use"));
  await open(api);
  await fireEvent.click(revertButton(screen.getByText("Группа «Телефоны»").closest("li")!));
  expect((await screen.findByRole("alert")).textContent).toContain("Используется в «Куда»: 1");
  await vi.waitFor(() => expect(api.getPlan).toHaveBeenCalledTimes(1));
});
