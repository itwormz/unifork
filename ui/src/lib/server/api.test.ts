import { afterEach, expect, test, vi } from "vitest";
import { lang } from "../i18n";
import {
  ApiError,
  acceptVersion,
  apply,
  destinationVersion,
  destinationVersions,
  events,
  errorText,
  getModel,
  getPlan,
  onStorageMissing,
  remove,
  saveGroup,
  saveRouting,
  setExitEnabled,
} from "./api";

afterEach(() => vi.unstubAllGlobals());

function reply(status: number, body = "", contentType = "text/plain") {
  const fetch = vi.fn(async (_path: string, _init?: RequestInit) => new Response(body || null, { status, headers: { "content-type": contentType } }));
  vi.stubGlobal("fetch", fetch);
  return fetch;
}

test("api_401_redirects_to_login", async () => {
  const assign = vi.fn();
  vi.stubGlobal("location", { assign });
  reply(401);
  await expect(getModel()).rejects.toMatchObject({ status: 401 });
  expect(assign).toHaveBeenCalledWith("/login");
});

test("api_409_carries_destination_ids", async () => {
  reply(409, JSON.stringify({ error: "used by destinations", code: "in_use", destinations: [3, 7] }), "application/json");
  const error = await remove("groups", 1).catch((e: unknown) => e);
  expect(error).toBeInstanceOf(ApiError);
  expect((error as ApiError).status).toBe(409);
  expect((error as ApiError).destinations).toEqual([3, 7]);
  expect((error as ApiError).message).toBe("Используется в «Куда»: 3, 7");
});

test("routing_is_put_on_its_destination", async () => {
  const fetch = reply(200, JSON.stringify({ id: 5 }), "application/json");
  await saveRouting(5, { groups: [1, 2], exits: ["vpn2", "vpn1"], enabled: true, kill_switch: true });
  expect(fetch.mock.calls[0][0]).toBe("/api/v2/destinations/5/routing");
  expect(fetch.mock.calls[0][1]).toMatchObject({
    method: "PUT",
    body: '{"groups":[1,2],"exits":["vpn2","vpn1"],"enabled":true,"kill_switch":true}',
  });
  // A refused check answers 422, worded like any invalid input.
  reply(422, JSON.stringify({ error: "WAN can only be the only exit" }), "application/json");
  const refused = (await saveRouting(5, { groups: [], exits: ["wan1", "vpn1"], enabled: true, kill_switch: false }).catch(
    (e: unknown) => e,
  )) as ApiError;
  expect(refused.message).toBe("Не удалось сохранить: WAN can only be the only exit");
});

test("api_503_without_volume_is_told_apart", async () => {
  reply(503, "storage not configured");
  const error = (await saveGroup(null, { name: "A" }).catch((e: unknown) => e)) as ApiError;
  expect(error.storageMissing).toBe(true);
  expect(error.message).toBe("Не сохранено");
  reply(503, "router unavailable");
  const other = (await getModel().catch((e: unknown) => e)) as ApiError;
  expect(other.storageMissing).toBe(false);
  expect(other.message).toBe("Нет связи с роутером");
});

test("storage_missing_is_reported_to_listeners", async () => {
  const listener = vi.fn();
  const stop = onStorageMissing(listener);
  reply(503, "router unavailable");
  await getModel().catch(() => {});
  expect(listener).not.toHaveBeenCalled();
  reply(503, "storage not configured");
  await apply([]).catch(() => {});
  expect(listener).toHaveBeenCalledTimes(1);
  stop();
  await apply([]).catch(() => {});
  expect(listener).toHaveBeenCalledTimes(1);
});

test("requests_use_the_session_cookie_and_json", async () => {
  const fetch = reply(200, JSON.stringify({ id: 4 }), "application/json");
  expect(await saveGroup(null, { name: "A", all: true })).toBe(4);
  expect(await saveGroup(4, { name: "A" })).toBe(4);
  const [first, second] = fetch.mock.calls;
  expect(first[0]).toBe("/api/v2/groups");
  expect(first[1]).toMatchObject({ method: "POST", credentials: "same-origin", body: '{"name":"A","all":true}' });
  expect(second[0]).toBe("/api/v2/groups/4");
  expect(second[1]?.method).toBe("PUT");
});

test("plan_and_apply_unwrap_items", async () => {
  reply(200, JSON.stringify({ items: [{ id: "destination:1" }] }), "application/json");
  expect(await getPlan()).toEqual([{ id: "destination:1" }]);
  const fetch = reply(200, JSON.stringify({ items: [{ id: "destination:1", result: "applied", reason: null }] }), "application/json");
  expect((await apply(["destination:2"]))[0].result).toBe("applied");
  expect(fetch.mock.calls[0]).toEqual([
    "/api/v2/plan/apply",
    expect.objectContaining({ body: '{"confirmed":["destination:2"]}' }),
  ]);
});

test("exit_enabled_answers_204", async () => {
  const fetch = reply(204);
  await setExitEnabled("vpn1", false);
  expect(fetch.mock.calls[0][0]).toBe("/api/v2/exits/vpn1/enabled");
});

test("network_failure_is_an_api_error", async () => {
  vi.stubGlobal("fetch", vi.fn(async () => Promise.reject(new TypeError("offline"))));
  await expect(getModel()).rejects.toMatchObject({ status: 0, message: "Нет связи с роутером" });
});

test("api_409_diverged_is_worded_apart_from_in_use", async () => {
  reply(409, JSON.stringify({ error: "router differs from applied", destinations: [2] }), "application/json");
  const diverged = (await remove("destinations", 1).catch((e: unknown) => e)) as ApiError;
  expect(diverged.reason).toBe("diverged");
  expect(diverged.destinations).toEqual([2]);
  expect(diverged.message).toBe("Роутер уже несёт часть изменений: 2");
  reply(409, JSON.stringify({ error: "used by destinations", destinations: [2] }), "application/json");
  const inUse = (await remove("groups", 1).catch((e: unknown) => e)) as ApiError;
  expect(inUse.reason).toBe("in_use");
  expect(inUse.message).toBe("Используется в «Куда»: 2");
  reply(409, "conflict");
  expect(((await remove("groups", 1).catch((e: unknown) => e)) as ApiError).reason).toBe("other");
});

test("api_403_and_not_imported_have_their_own_words", async () => {
  reply(403, "forbidden");
  expect(((await remove("groups", 1).catch((e: unknown) => e)) as ApiError).message).toBe(
    "Запрос отклонён: обновите страницу",
  );
  reply(503, "router rules not imported yet");
  expect(((await saveGroup(null, { name: "A" }).catch((e: unknown) => e)) as ApiError).message).toBe(
    "Роутер ещё не прочитан, повторите позже",
  );
});

test("error_text_prefers_the_api_message", () => {
  expect(errorText(new ApiError(404, "Не найдено"))).toBe("Не найдено");
  expect(errorText(new Error("boom"))).toBe("Не удалось выполнить действие");
});

test("destination_versions_reads_the_list", async () => {
  const fetch = reply(200, JSON.stringify([{ id: 2, created_at: 5, status: "Current", count: 3, added: 1, removed: 0 }]), "application/json");
  const list = await destinationVersions(4);
  expect(fetch.mock.calls[0][0]).toBe("/api/v2/destinations/4/versions");
  expect(list[0].count).toBe(3);
});

test("api_409_prefers_code_over_text", async () => {
  reply(409, JSON.stringify({ error: "reworded", code: "diverged", destinations: [4] }), "application/json");
  const diverged = (await remove("destinations", 1).catch((e: unknown) => e)) as ApiError;
  expect(diverged.reason).toBe("diverged");
  expect(diverged.message).toBe("Роутер уже несёт часть изменений: 4");
  reply(409, JSON.stringify({ error: "used by destinations", code: "diverged", destinations: [4] }), "application/json");
  expect(((await remove("destinations", 1).catch((e: unknown) => e)) as ApiError).reason).toBe("diverged");
  reply(409, JSON.stringify({ error: "reworded", code: "in_use", destinations: [5] }), "application/json");
  expect(((await remove("groups", 1).catch((e: unknown) => e)) as ApiError).reason).toBe("in_use");
  reply(409, JSON.stringify({ error: "used by destinations", code: "unknown", destinations: [5] }), "application/json");
  expect(((await remove("groups", 1).catch((e: unknown) => e)) as ApiError).reason).toBe("in_use");
});

test("version_calls_hit_their_paths", async () => {
  const fetch = reply(200, JSON.stringify({ items: [{ id: "destination:3", result: "applied", reason: null }] }), "application/json");
  expect(await acceptVersion(3, 7)).toEqual([{ id: "destination:3", result: "applied", reason: null }]);
  expect(fetch.mock.calls[0][0]).toBe("/api/v2/destinations/3/versions/7/accept");
  expect(fetch.mock.calls[0][1]?.method).toBe("POST");
  const detail = reply(200, JSON.stringify({ id: 7, entries: [] }), "application/json");
  await destinationVersion(3, 7);
  expect(detail.mock.calls[0][0]).toBe("/api/v2/destinations/3/versions/7");
  expect(detail.mock.calls[0][1]?.method).toBe("GET");
});

test("api_error_text_follows_the_language", async () => {
  reply(503, "router unavailable");
  const error = await getModel().catch((e: unknown) => e);
  expect(errorText(error)).toBe("Нет связи с роутером");
  lang.set("en");
  expect(errorText(error)).toBe("No connection to the router");
});

test("events_call", async () => {
  const list = [{ id: 1, at: 5, level: "info", kind: "applied", object: "destination:5", params: {}, text: "x" }];
  const fetch = reply(200, JSON.stringify({ events: list }), "application/json");
  expect(await events("destination:5", 5)).toEqual(list);
  expect(fetch.mock.calls[0][0]).toBe("/api/v2/events?object=destination%3A5&limit=5");
  await events();
  expect(fetch.mock.calls[1][0]).toBe("/api/v2/events");
});
