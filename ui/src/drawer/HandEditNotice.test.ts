import { fireEvent, render, screen, within } from "@testing-library/svelte";
import { expect, test, vi } from "vitest";
import { EDIT, handEdited } from "../../tests/fixtures/handedit";
import { overlapping } from "../../tests/fixtures/overlap";
import { ApiError } from "../lib/server/api";
import { HELD } from "../lib/shell/held";
import { current } from "../lib/model/model";
import type { Model } from "../lib/server/types";
import DestinationOverview from "./DestinationOverview.svelte";
import HandEditNotice from "./HandEditNotice.svelte";

const destination = (m: Model, id = 3) => current(m.destinations.find((s) => current(s)?.id === id)!)!;

function mount(d = destination(handEdited()), compact = false) {
  const api = { keepHandEdit: vi.fn(async () => {}), restoreHandEdit: vi.fn(async () => {}) };
  const onchanged = vi.fn(async () => true);
  render(HandEditNotice, { d, edit: EDIT, compact, api, onchanged });
  return { api, onchanged };
}

test("the_notice_tells_both_lists_and_what_each_choice_does", () => {
  mount();
  const note = screen.getByRole("note", { name: "Адреса изменили на роутере вручную" });
  expect(within(note).getByText("По доменам").nextElementSibling!.textContent).toMatch(/^4 IP \(обновлено в /);
  expect(within(note).getByText("На роутере").nextElementSibling!.textContent).toBe("5 IP — добавлено: 203.0.113.9");
  expect(within(note).getByText("Роутер не изменится: 5 IP")).toBeTruthy();
  expect(within(note).getByText("«Куда» станет списком адресов")).toBeTruthy();
  expect(within(note).getByText("Роутер сразу перезапишется: 4 IP")).toBeTruthy();
  expect(within(note).getByText("Уйдёт: 203.0.113.9")).toBeTruthy();
  expect(within(note).getByRole("button", { name: "Оставить 5 IP" })).toBeTruthy();
  expect(within(note).getByRole("button", { name: "Вернуть 4 IP" })).toBeTruthy();
});

test("keeping_and_bringing_back_call_the_server_then_reread", async () => {
  const { api, onchanged } = mount();
  await fireEvent.click(screen.getByRole("button", { name: "Оставить 5 IP" }));
  expect(api.keepHandEdit).toHaveBeenCalledWith(3, "rev-1");
  await vi.waitFor(() => expect(onchanged).toHaveBeenCalledTimes(1));
  await fireEvent.click(screen.getByRole("button", { name: "Вернуть 4 IP" }));
  expect(api.restoreHandEdit).toHaveBeenCalledWith(3, "rev-1");
  await vi.waitFor(() => expect(onchanged).toHaveBeenCalledTimes(2));
});

test("a_refused_choice_is_told", async () => {
  const { api, onchanged } = mount();
  api.restoreHandEdit.mockRejectedValueOnce(new ApiError(422, "the router refused"));
  await fireEvent.click(screen.getByRole("button", { name: "Вернуть 4 IP" }));
  expect(await screen.findByRole("alert")).toBeTruthy();
  expect(onchanged).not.toHaveBeenCalled();
});

test("a_restore_the_router_took_but_the_server_did_not_save_is_told_as_made", async () => {
  const { api } = mount();
  api.restoreHandEdit.mockRejectedValueOnce(new ApiError(500, "not saved", undefined, "other", "", "not_saved"));
  await fireEvent.click(screen.getByRole("button", { name: "Вернуть 4 IP" }));
  expect((await screen.findByRole("alert")).textContent).toBe(
    "На роутере снова отслеживаемые адреса, а UniFork не смог это сохранить: сохранит при следующей проверке роутера",
  );
  for (const name of ["Оставить 5 IP", "Вернуть 4 IP"]) {
    expect((screen.getByRole("button", { name }) as HTMLButtonElement).disabled).toBe(true);
  }
});

test("a_choice_about_an_older_look_rereads_the_model", async () => {
  const { api, onchanged } = mount();
  api.keepHandEdit.mockRejectedValueOnce(new ApiError(409, "conflict"));
  await fireEvent.click(screen.getByRole("button", { name: "Оставить 5 IP" }));
  expect((await screen.findByRole("alert")).textContent).toBe(
    "Правило на роутере уже изменилось: показаны новые данные, выберите ещё раз",
  );
  expect(onchanged).toHaveBeenCalledTimes(1);
});

test("a_reread_that_fails_is_not_told_as_new_data", async () => {
  const { api, onchanged } = mount();
  api.keepHandEdit.mockRejectedValueOnce(new ApiError(409, "conflict"));
  onchanged.mockResolvedValueOnce(false);
  await fireEvent.click(screen.getByRole("button", { name: "Оставить 5 IP" }));
  expect((await screen.findByRole("alert")).textContent).toBe(
    "Правило на роутере уже изменилось, а новые данные загрузить не удалось: обновите страницу",
  );
});

test("a_made_choice_whose_reread_fails_is_not_offered_again", async () => {
  const { api, onchanged } = mount();
  onchanged.mockResolvedValueOnce(false);
  await fireEvent.click(screen.getByRole("button", { name: "Оставить 5 IP" }));
  expect((await screen.findByRole("alert")).textContent).toBe(
    "Выбор сделан, а новые данные загрузить не удалось: обновите страницу",
  );
  for (const name of ["Оставить 5 IP", "Вернуть 4 IP"]) {
    expect((screen.getByRole("button", { name }) as HTMLButtonElement).disabled).toBe(true);
  }
  await fireEvent.click(screen.getByRole("button", { name: "Вернуть 4 IP" }));
  expect(api.restoreHandEdit).not.toHaveBeenCalled();
});

test("the_drawer_is_held_while_a_choice_runs", async () => {
  const api = { keepHandEdit: vi.fn(async () => {}), restoreHandEdit: vi.fn(async () => {}) };
  let finish = () => {};
  api.restoreHandEdit.mockImplementationOnce(() => new Promise<void>((done) => (finish = done)));
  const held = vi.fn();
  const props = { d: destination(handEdited()), edit: EDIT, api, onchanged: async () => true };
  render(HandEditNotice, { props, context: new Map([[HELD, held]]) });

  await fireEvent.click(screen.getByRole("button", { name: "Вернуть 4 IP" }));
  await vi.waitFor(() => expect(held).toHaveBeenLastCalledWith(true));
  finish();
  await vi.waitFor(() => expect(held).toHaveBeenLastCalledWith(false));
});

test("a_refusal_stays_with_its_destination", async () => {
  const api = { keepHandEdit: vi.fn(async () => {}), restoreHandEdit: vi.fn(async () => {}) };
  api.restoreHandEdit.mockRejectedValueOnce(new ApiError(422, "the router refused"));
  const d = destination(handEdited());
  const { rerender } = render(HandEditNotice, { d, edit: EDIT, api, onchanged: vi.fn() });
  await fireEvent.click(screen.getByRole("button", { name: "Вернуть 4 IP" }));
  expect(await screen.findByRole("alert")).toBeTruthy();
  await rerender({ d: { ...d, id: 4 } });
  expect(screen.queryByRole("alert")).toBeNull();
});

test("a_list_is_worded_as_a_list", () => {
  const m = handEdited();
  const d = { ...destination(m), kind: "List" as const };
  mount(d);
  expect(screen.getByText("По ссылке")).toBeTruthy();
  expect(screen.getByText("Вернуть адреса по ссылке")).toBeTruthy();
  expect(screen.getByText("По ссылке больше не обновляется")).toBeTruthy();
});

test("the_overview_words_the_choice_by_the_applied_source_under_a_draft", () => {
  const m = handEdited();
  const entry = m.destinations.find((s) => current(s)?.id === 3)!;
  entry.draft = { Upsert: { ...entry.applied!, kind: "List", domains: [], list_url: "https://lists.example.com/a.txt" } };
  render(DestinationOverview, { model: m, entry, d: current(entry)!, onchanged: vi.fn() } as never);
  const note = screen.getByRole("note", { name: "Адреса изменили на роутере вручную" });
  expect(within(note).getByText("По доменам")).toBeTruthy();
  expect(within(note).queryByText("По ссылке")).toBeNull();
});

test("the_overview_puts_the_choice_first_and_short_beside_an_overlap", () => {
  const m = handEdited(overlapping());
  const entry = m.destinations.find((s) => current(s)?.id === 3)!;
  render(DestinationOverview, { model: m, entry, d: current(entry)!, onchanged: vi.fn() } as never);
  const notes = screen.getAllByRole("note");
  expect(notes).toHaveLength(2);
  expect(notes[0].getAttribute("aria-label")).toBe("Адреса изменили на роутере вручную");
  expect(within(notes[0]).queryByText("По доменам")).toBeNull();
  expect(within(notes[0]).getByText("На роутере")).toBeTruthy();
  expect(within(notes[1]).getByText("Пересекается с «Офис»")).toBeTruthy();
});
