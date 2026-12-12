import { render, screen } from "@testing-library/svelte";
import { expect, test, vi } from "vitest";
import { model } from "../../tests/fixtures/model";
import type { EventView } from "../lib/server/types";
import RecentEvents from "./RecentEvents.svelte";

const event = (id: number, text: string): EventView => ({
  id,
  at: 1_700_000_000 - id,
  level: "info",
  kind: "x",
  object: "destination:1",
  params: {},
  text,
});

const props = (api: { events: unknown }, of = "destination:1", version = 0) => ({ of, api: api as never, model: model(), version });

test("events_error_line_shown", async () => {
  const api = { events: vi.fn(async () => Promise.reject(new Error("down"))) };
  render(RecentEvents, props(api));
  expect((await screen.findByRole("alert")).textContent).toContain("Не удалось загрузить события");
  expect(screen.queryByText("Событий нет")).toBeNull();
});

test("events_load_for_the_object_and_again_when_the_version_grows", async () => {
  const api = { events: vi.fn(async () => [event(1, "Первое")]) };
  const { rerender } = render(RecentEvents, props(api));
  expect(await screen.findByText("Первое")).toBeTruthy();
  expect(api.events).toHaveBeenCalledWith("destination:1", 5);
  await rerender(props(api, "destination:1", 1));
  await vi.waitFor(() => expect(api.events).toHaveBeenCalledTimes(2));
});

test("another_object_clears_the_old_list_and_a_stale_answer_is_dropped", async () => {
  const answers: ((l: EventView[]) => void)[] = [];
  const api = { events: vi.fn(() => new Promise<EventView[]>((r) => answers.push(r))) };
  const { rerender } = render(RecentEvents, props(api));
  await rerender(props(api, "group:1"));
  await vi.waitFor(() => expect(api.events).toHaveBeenCalledTimes(2));
  answers[1]([event(2, "Новое")]);
  expect(await screen.findByText("Новое")).toBeTruthy();
  answers[0]([event(1, "Старое")]);
  await Promise.resolve();
  expect(screen.queryByText("Старое")).toBeNull();
  expect(screen.getByText("Новое")).toBeTruthy();
});
