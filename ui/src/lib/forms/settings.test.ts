import { expect, test } from "vitest";
import { checkRefresh, formOf, presetForm, refreshHints, refreshPreset, refreshPresets } from "./settings";
import type { RefreshSettings } from "../server/types";

const base: RefreshSettings = {
  resolvers: [],
  ttl_min: 300,
  ttl_max: 3600,
  list_minutes: 60,
  stale_after: 3,
  shrink: 0.5,
  grow: 2,
  widest_v4: 8,
  widest_v6: 32,
  keep_days: 30,
  keep_count: 20,
};

test("zero_stale_after_and_keep_days_are_accepted_like_the_server", () => {
  const result = checkRefresh(base, { ...formOf(base), stale: "0", keepDays: "0" });
  expect(result.ok && [result.value.stale_after, result.value.keep_days]).toEqual([0, 0]);
});

test("keep_count_zero_has_its_own_message", () => {
  const result = checkRefresh(base, { ...formOf(base), keepCount: "0", stale: "x" });
  expect(result.ok).toBe(false);
  if (result.ok) return;
  expect(result.errors.keepCount).toBe("refresh.err.int");
  expect(result.errors.stale).toBe("refresh.err.whole");
});

test("a_stored_value_above_a_million_saves_again", () => {
  const big = { ...base, stale_after: 5_000_000, keep_days: 4_294_967_295, keep_count: 2_000_000 };
  const result = checkRefresh(big, formOf(big));
  expect(result.ok).toBe(true);
  // The server keeps these in 32 bits.
  const over = checkRefresh(base, { ...formOf(base), keepDays: "4294967296" });
  expect(over.ok).toBe(false);
});

test("preset matching uses values and preserves independently configured DNS resolvers", () => {
  for (const preset of refreshPresets) {
    const form = presetForm(preset);
    const current = { ...base, resolvers: ["192.0.2.53"] };
    expect(refreshPreset(current, form)).toBe(preset);
    expect(refreshPreset(current, { ...form, stale: "5" })).toBe("custom");
    expect(checkRefresh(current, form)).toMatchObject({ ok: true, value: { resolvers: current.resolvers } });
  }
  expect(presetForm("normal")).toEqual(formOf({ ...base, grow: 3 }));
});

test("shrink factors preserve stored ratios and invert entered multipliers", () => {
  for (const shrink of [0.5, 0.3, 0.707, 1 - Number.EPSILON / 2, 1e-310, Number.MIN_VALUE]) {
    const saved = { ...base, shrink };
    const displayed = formOf(saved);
    expect(displayed.shrink).not.toMatch(/Infinity|NaN/);
    expect(checkRefresh(saved, displayed)).toEqual({ ok: true, value: saved });
  }
  expect(formOf(base).shrink).toBe("2");
  expect(checkRefresh(base, { ...formOf(base), shrink: "2,5" })).toMatchObject({ ok: true, value: { shrink: 0.4 } });
  expect(checkRefresh(base, { ...formOf(base), shrink: "2e+323" })).toMatchObject({ ok: true, value: { shrink: Number.MIN_VALUE } });
  for (const shrink of ["0", "1", "Infinity", "", "1e324"]) {
    expect(checkRefresh(base, { ...formOf(base), shrink })).toMatchObject({ ok: false, errors: { ratio: "refresh.err.ratio" } });
  }
});

test("hints reflect the actual stale windows and IPv4 prefix size", () => {
  const form = presetForm("normal");
  expect(refreshHints(form)).toEqual({ domainSeconds: 10800, listSeconds: 10800, ipv4Count: 16777216 });
  expect(refreshHints({ ...form, ttlMax: "1.1", list: "5", stale: "2", widest4: "32" }))
    .toEqual({ domainSeconds: 132, listSeconds: 600, ipv4Count: 1 });
  expect(refreshHints({ ...form, stale: "", widest4: "33" }))
    .toEqual({ domainSeconds: null, listSeconds: null, ipv4Count: null });
});

test("existing TTLs stored in whole seconds survive conversion to minutes", () => {
  for (const ttl_min of [60, 61, 308, 3600, 86399, 86400]) {
    const settings = { ...base, ttl_min, ttl_max: 86400 };
    expect(checkRefresh(settings, formOf(settings))).toEqual({ ok: true, value: settings });
  }
});
