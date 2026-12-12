import { fireEvent, render, screen, within } from "@testing-library/svelte";
import { expect, test, vi } from "vitest";
import { model } from "../../tests/fixtures/model";
import { ApiError } from "../lib/server/api";
import type { EventView } from "../lib/server/types";
import EventList from "../components/EventList.svelte";
import JournalScreen from "./JournalScreen.svelte";

const event = (id: number, at: number, object: string, text: string, level: EventView["level"] = "info"): EventView => ({
  id,
  at,
  level,
  kind: "x",
  object,
  params: {},
  text,
});

function mount(events: EventView[] | ((object?: string) => Promise<EventView[]>)) {
  const api = {
    events: vi.fn(typeof events === "function" ? events : async (_object?: string, _limit?: number) => events),
  };
  const props = { model: model(), api };
  return { api, props, ...render(JournalScreen, props as never) };
}

const rows = () => screen.queryAllByRole("listitem").map((li) => li.textContent ?? "");

test("journal_screen_filters_like_before", async () => {
  const { api } = mount([
    event(1, 1_700_000_000, "router", "старое"),
    event(3, 1_700_000_200, "destination:1", "новое", "warn"),
    event(2, 1_700_000_100, "exit:vpn1", "среднее", "error"),
  ]);
  await screen.findByText("новое");
  const list = rows();
  expect(list.map((r) => ["новое", "среднее", "старое"].find((w) => r.includes(w)))).toEqual(["новое", "среднее", "старое"]);
  expect(list[0]).toContain("Офис");
  expect(list[0]).toContain(new Date(1_700_000_200 * 1000).toLocaleString("ru"));
  expect(list[0]).toContain("внимание");
  expect(list[2]).toContain("Роутер");
  expect(api.events).toHaveBeenCalledTimes(1);

  const filter = screen.getByLabelText("Объект") as HTMLSelectElement;
  const names = within(filter).getAllByRole("option").map((o) => o.textContent);
  expect(names[0]).toBe("Все");
  expect(names).toContain("Роутер");
  expect(names).toContain("Офис");
  await fireEvent.change(filter, { target: { value: "exit:vpn1" } });
  expect(api.events.mock.calls.at(-1)![0]).toBe("exit:vpn1");
  await fireEvent.change(filter, { target: { value: "" } });
  expect(api.events.mock.calls.at(-1)![0]).toBeUndefined();
  await fireEvent.click(screen.getByRole("button", { name: "Обновить" }));
  expect(api.events).toHaveBeenCalledTimes(4);
});

test("journal_screen_shows_a_load_error_not_an_empty_list", async () => {
  mount(async () => {
    throw new ApiError(500, "boom");
  });
  expect(await screen.findByRole("alert")).toBeTruthy();
  expect(screen.queryByText("Событий нет")).toBeNull();
});

test("journal_screen_ignores_a_stale_answer", async () => {
  const waiting: ((e: EventView[]) => void)[] = [];
  const { api } = mount(() => new Promise<EventView[]>((r) => waiting.push(r)));
  await fireEvent.click(screen.getByRole("button", { name: "Обновить" }));
  expect(api.events).toHaveBeenCalledTimes(2);
  waiting[1]([event(2, 1_700_000_000, "router", "свежее")]);
  await screen.findByText("свежее");
  waiting[0]([event(1, 1_600_000_000, "router", "устаревшее")]);
  await Promise.resolve();
  expect(screen.queryByText("устаревшее")).toBeNull();
  expect(screen.getByText("свежее")).toBeTruthy();
});

test("error_event_row_takes_the_error_class", () => {
  const { container } = render(EventList, { props: { events: [event(1, 1_700_000_000, "exit:vpn1", "сбой", "error")], model: model() } });
  const row = container.querySelector("li")!;
  expect(row.classList.contains("error")).toBe(true);
});
