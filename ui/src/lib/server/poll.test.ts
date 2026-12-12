import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { model } from "../../../tests/fixtures/model";
import { startPolling } from "./poll";

const ok = () => new Response(JSON.stringify(model()), { status: 200 });

beforeEach(() => {
  vi.useFakeTimers();
  vi.setSystemTime(1_000_000);
});
afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

test("poll_reports_last_success", async () => {
  let up = true;
  const fetch = vi.fn(async () => (up ? ok() : new Response("x", { status: 503 })));
  vi.stubGlobal("fetch", fetch);
  const onModel = vi.fn();
  const onError = vi.fn();
  const poller = startPolling(onModel, onError, 60000);
  expect(poller.lastSuccess()).toBeNull();
  await vi.advanceTimersByTimeAsync(0);
  expect(onModel).toHaveBeenCalledTimes(1);
  expect(poller.lastSuccess()).toBe(1_000_000);

  up = false;
  await vi.advanceTimersByTimeAsync(60000);
  expect(fetch).toHaveBeenCalledTimes(2);
  expect(onError).toHaveBeenCalledTimes(1);
  expect(poller.lastSuccess()).toBe(1_000_000);
  expect(poller.secondsSinceSuccess()).toBe(60);
  poller.stop();
});

test("each_poller_keeps_its_own_last_success", async () => {
  vi.stubGlobal("fetch", vi.fn(async () => ok()));
  const first = startPolling(vi.fn(), vi.fn(), 60000);
  await vi.advanceTimersByTimeAsync(0);
  const second = startPolling(vi.fn(), vi.fn(), 60000);
  expect(second.lastSuccess()).toBeNull();
  expect(first.lastSuccess()).toBe(1_000_000);
  first.stop();
  second.stop();
});

test("refresh_reads_again_and_stop_ends_the_timer", async () => {
  const fetch = vi.fn(async () => ok());
  vi.stubGlobal("fetch", fetch);
  const poller = startPolling(vi.fn(), vi.fn(), 60000);
  await vi.advanceTimersByTimeAsync(0);
  expect(await poller.refresh()).toBe(true);
  expect(fetch).toHaveBeenCalledTimes(2);
  fetch.mockResolvedValueOnce(new Response("x", { status: 503 }));
  expect(await poller.refresh()).toBe(false);
  expect(fetch).toHaveBeenCalledTimes(3);
  poller.stop();
  await vi.advanceTimersByTimeAsync(180000);
  expect(fetch).toHaveBeenCalledTimes(3);
});
