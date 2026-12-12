import { afterEach, expect, test, vi } from "vitest";
import { canLeave, guard, setAsker } from "./guard.svelte";
import { parseHash, route, startRouting } from "./route.svelte";

afterEach(() => {
  guard.dirty = false;
  history.replaceState(null, "", location.pathname);
});

test("parse_hash_defaults_to_map", () => {
  for (const hash of ["", "#", "#/", "#/nowhere", "#/map"]) {
    expect(parseHash(hash)).toEqual({ screen: "map", section: "router" });
  }
  expect(parseHash("#/journal")).toEqual({ screen: "journal", section: "router" });
});

test("parse_hash_settings_section", () => {
  expect(parseHash("#/settings/dns")).toEqual({ screen: "settings", section: "dns" });
  expect(parseHash("#/settings/notifications")).toEqual({ screen: "settings", section: "notifications" });
});

test("unknown_section_falls_back_to_router", () => {
  expect(parseHash("#/settings/bogus")).toEqual({ screen: "settings", section: "router" });
  expect(parseHash("#/settings")).toEqual({ screen: "settings", section: "router" });
});

test("can_leave_asks_only_when_dirty_and_clears_on_yes", async () => {
  const ask = vi.fn(async () => true);
  setAsker(ask);
  expect(await canLeave()).toBe(true);
  expect(ask).not.toHaveBeenCalled();
  guard.dirty = true;
  expect(await canLeave()).toBe(true);
  expect(guard.dirty).toBe(false);
  guard.dirty = true;
  ask.mockResolvedValueOnce(false);
  expect(await canLeave()).toBe(false);
  expect(guard.dirty).toBe(true);
});

test("two_asks_during_one_open_dialog_get_one_question_and_one_answer", async () => {
  let answer: (v: boolean) => void = () => {};
  const ask = vi.fn(() => new Promise<boolean>((r) => (answer = r)));
  setAsker(ask);
  guard.dirty = true;
  const first = canLeave();
  const second = canLeave();
  expect(ask).toHaveBeenCalledOnce();
  answer(true);
  expect(await Promise.all([first, second])).toEqual([true, true]);
  expect(guard.dirty).toBe(false);
});

const settle = () => new Promise((r) => setTimeout(r, 20));
let answer: (v: boolean) => void = () => {};
const asks = vi.fn();
function start() {
  history.replaceState(null, "", "#/map");
  const stop = startRouting();
  asks.mockClear();
  setAsker(() => {
    asks();
    return new Promise<boolean>((r) => (answer = r));
  });
  return stop;
}
const gone = async () => {
  history.back();
  await vi.waitFor(() => expect(location.hash).toBe("#/map"));
};

test("dirty_push_restores_the_address_and_waits_for_the_answer", async () => {
  const stop = start();
  guard.dirty = true;
  location.hash = "#/journal";
  await vi.waitFor(() => expect(asks).toHaveBeenCalled());
  expect(location.hash).toBe("#/map");
  expect(route.screen).toBe("map");
  answer(true);
  await vi.waitFor(() => expect(route.screen).toBe("journal"));
  expect(location.hash).toBe("#/journal");
  stop();
});

test("two_hashchanges_during_one_dialog_ask_once", async () => {
  const stop = start();
  guard.dirty = true;
  location.hash = "#/journal";
  await vi.waitFor(() => expect(asks).toHaveBeenCalled());
  location.hash = "#/settings";
  await settle();
  expect(asks).toHaveBeenCalledOnce();
  answer(false);
  await settle();
  expect(route.screen).toBe("map");
  expect(location.hash).toBe("#/map");
  expect(guard.dirty).toBe(true);
  stop();
});

test("back_refused_keeps_the_entries_and_the_screen", async () => {
  const stop = start();
  location.hash = "#/journal";
  await vi.waitFor(() => expect(route.screen).toBe("journal"));
  const length = history.length;
  guard.dirty = true;
  history.back();
  await vi.waitFor(() => expect(asks).toHaveBeenCalled());
  answer(false);
  await vi.waitFor(() => expect(location.hash).toBe("#/journal"));
  await settle();
  expect(route.screen).toBe("journal");
  expect(history.length).toBe(length);
  expect(asks).toHaveBeenCalledOnce();
  // The entry below is still the map: Back (now clean) goes there.
  guard.dirty = false;
  await gone();
  expect(route.screen).toBe("map");
  expect(history.length).toBe(length);
  stop();
});

test("back_accepted_stays_where_the_browser_put_it", async () => {
  const stop = start();
  location.hash = "#/journal";
  await vi.waitFor(() => expect(route.screen).toBe("journal"));
  const length = history.length;
  guard.dirty = true;
  history.back();
  await vi.waitFor(() => expect(asks).toHaveBeenCalled());
  answer(true);
  await vi.waitFor(() => expect(route.screen).toBe("map"));
  await settle();
  expect(location.hash).toBe("#/map");
  expect(history.length).toBe(length);
  // Forward still leads to the journal: nothing was overwritten.
  history.forward();
  await vi.waitFor(() => expect(route.screen).toBe("journal"));
  stop();
});

test("forward_refused_goes_back_to_the_entry_it_came_from", async () => {
  const stop = start();
  location.hash = "#/journal";
  await vi.waitFor(() => expect(route.screen).toBe("journal"));
  await gone();
  await vi.waitFor(() => expect(route.screen).toBe("map"));
  guard.dirty = true;
  history.forward();
  await vi.waitFor(() => expect(asks).toHaveBeenCalled());
  answer(false);
  await vi.waitFor(() => expect(location.hash).toBe("#/map"));
  await settle();
  expect(route.screen).toBe("map");
  stop();
});
