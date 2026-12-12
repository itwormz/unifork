import { afterEach, expect, test, vi } from "vitest";
import { applyOrder, loadOrder, move, saveOrder } from "./order";

const cards = (...keys: string[]) => keys.map((key) => ({ key }));
const keys = (list: { key: string }[]) => list.map((c) => c.key);

afterEach(() => {
  vi.unstubAllGlobals();
  localStorage.clear();
});

test("apply_order_keeps_unknown_at_end", () => {
  // "x" is gone from the model; "c" and "d" are new: they follow in model order.
  expect(keys(applyOrder(cards("a", "b", "c", "d"), ["b", "x", "a"]))).toEqual(["b", "a", "c", "d"]);
  expect(keys(applyOrder(cards("a", "b"), []))).toEqual(["a", "b"]);
  // A key saved twice counts once.
  expect(keys(applyOrder(cards("a", "b"), ["b", "b"]))).toEqual(["b", "a"]);
});

test("move_reorders", () => {
  expect(move([], ["a", "b", "c"], "c", 0)).toEqual(["c", "a", "b"]);
  // Shown as b, a, c; "a" goes to the end.
  expect(move(["b", "a"], ["a", "b", "c"], "a", 2)).toEqual(["b", "c", "a"]);
  // One down, one up.
  expect(move([], ["a", "b", "c"], "b", 2)).toEqual(["a", "c", "b"]);
  expect(move([], ["a", "b", "c"], "b", 0)).toEqual(["b", "a", "c"]);
  // Out of range is clamped; saved keys no longer on the map are dropped.
  expect(move(["gone", "a"], ["a", "b"], "a", 9)).toEqual(["b", "a"]);
  expect(move([], ["a", "b"], "b", -3)).toEqual(["b", "a"]);
});

test("order_survives_missing_or_garbled_storage", () => {
  localStorage.setItem("unifork.order", JSON.stringify({ who: ["group:2", 7], where: "x" }));
  expect(loadOrder()).toEqual({ who: ["group:2"], where: [], via: [] });

  vi.stubGlobal("localStorage", undefined);
  expect(loadOrder()).toEqual({ who: [], where: [], via: [] });
  expect(() => saveOrder({ who: ["a"], where: [], via: [] })).not.toThrow();
});
