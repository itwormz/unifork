// Checks of the refresh settings before they are sent, mirroring `validate` in
// src/core/refresh.rs, so a bad value is shown at its field first.

import { ApiError } from "../server/api";
export { checkResolvers, MAX_RESOLVERS } from "./destination";
import type { Key } from "../i18n";
import { SERVER_RU } from "../i18n/ru";
import type { RefreshSettings } from "../server/types";

/** Where an error is shown: one field, or the pair or group it belongs to. */
export type SettingsField =
  | "resolvers"
  | "ttl"
  | "list"
  | "stale"
  | "ratio"
  | "widest"
  | "keepDays"
  | "keepCount";

/** The text key of each field's error, worded where it is shown. */
export type Errors = Partial<Record<SettingsField, Key>>;

/** What the number fields hold, as typed. */
export interface RefreshForm {
  ttlMin: string;
  ttlMax: string;
  list: string;
  stale: string;
  shrink: string;
  grow: string;
  widest4: string;
  widest6: string;
  keepDays: string;
  keepCount: string;
}

export const formOf = (s: RefreshSettings): RefreshForm => ({
  ttlMin: String(s.ttl_min / 60),
  ttlMax: String(s.ttl_max / 60),
  list: String(s.list_minutes),
  stale: String(s.stale_after),
  shrink: shrinkMultiplier(s.shrink),
  grow: String(s.grow),
  widest4: String(s.widest_v4),
  widest6: String(s.widest_v6),
  keepDays: String(s.keep_days),
  keepCount: String(s.keep_count),
});

const normal: Omit<RefreshSettings, "resolvers"> = {
  ttl_min: 300, ttl_max: 3600, list_minutes: 60, stale_after: 3,
  shrink: 0.5, grow: 3, widest_v4: 8, widest_v6: 32, keep_days: 30, keep_count: 20,
};

const presets = {
  gentle: { ...normal, ttl_min: 900, ttl_max: 7200, list_minutes: 180 },
  normal,
  frequent: { ...normal, ttl_min: 60, ttl_max: 900, list_minutes: 15 },
};

export const refreshPresets = ["gentle", "normal", "frequent"] as const;
type Preset = typeof refreshPresets[number];

export function presetForm(preset: Preset): RefreshForm {
  return formOf({ ...presets[preset], resolvers: [] });
}

export function refreshPreset(base: RefreshSettings, form: RefreshForm): Preset | "custom" {
  const checked = checkRefresh(base, form);
  if (!checked.ok) return "custom";
  return refreshPresets.find((preset) =>
    Object.entries(presets[preset]).every(([key, value]) => checked.value[key as keyof typeof normal] === value),
  ) ?? "custom";
}

export function shrinkMultiplier(ratio: number): string {
  const multiplier = 1 / ratio;
  if (Number.isFinite(multiplier)) return String(multiplier);
  // A valid subnormal ratio can have a reciprocal outside the f64 range.
  const [mantissa, exponent] = (1 / (ratio * 1e308)).toExponential().split("e");
  return `${mantissa}e+${308 + Number(exponent)}`;
}

function shrinkRatio(text: string, previous: number): number | null {
  const multiplier = decimal(text);
  if (text.trim().replace(",", ".") === shrinkMultiplier(previous)) return previous;
  if (multiplier !== null && Number.isFinite(multiplier)) return 1 / multiplier;
  const scientific = /^([0-9]+(?:[.,][0-9]+)?)e\+?(30[89]|31[0-9]|32[0-4])$/i.exec(text.trim());
  return scientific ? (1 / Number(scientific[1].replace(",", "."))) * 10 ** (308 - Number(scientific[2])) * 1e-308 : null;
}

function ttlSeconds(text: string): number | null {
  const minutes = decimal(text);
  if (minutes === null) return null;
  const seconds = minutes * 60;
  const rounded = Math.round(seconds);
  return Math.abs(seconds - rounded) < 1e-8 ? rounded : null;
}

export function refreshHints(form: RefreshForm) {
  const stale = whole(form.stale);
  const domainInterval = ttlSeconds(form.ttlMax);
  const listInterval = whole(form.list);
  const prefix = whole(form.widest4);
  return {
    domainSeconds: within(stale, 0, U32) && within(domainInterval, 60, 86400) ? stale * domainInterval : null,
    listSeconds: within(stale, 0, U32) && within(listInterval, 5, 1440) ? stale * listInterval * 60 : null,
    ipv4Count: within(prefix, 0, 32) ? 2 ** (32 - prefix) : null,
  };
}

/** A whole number from typed text; `null` for anything else. */
function whole(text: string): number | null {
  const s = text.trim();
  return /^\d{1,16}$/.test(s) ? Number(s) : null;
}

/** The largest value the server keeps in 32 bits. */
const U32 = 4_294_967_295;

function decimal(text: string): number | null {
  const s = text.trim().replace(",", ".");
  return /^\d+(\.\d+)?(e[+-]?\d+)?$/i.test(s) ? Number(s) : null;
}

const within = (n: number | null, min: number, max: number): n is number => n !== null && n >= min && n <= max;

/** The settings with the form applied, or the errors to show; `base` keeps what the form does not hold. */
export function checkRefresh(
  base: RefreshSettings,
  form: RefreshForm,
): { ok: true; value: RefreshSettings } | { ok: false; errors: Errors } {
  const errors: Errors = {};
  const ttlMin = ttlSeconds(form.ttlMin);
  const ttlMax = ttlSeconds(form.ttlMax);
  if (!within(ttlMin, 60, 86400) || !within(ttlMax, 60, 86400) || ttlMin > ttlMax) {
    errors.ttl = "refresh.err.ttl";
  }
  const list = whole(form.list);
  if (!within(list, 5, 1440)) errors.list = "refresh.err.list";
  const stale = whole(form.stale);
  if (!within(stale, 0, U32)) errors.stale = "refresh.err.whole";
  const shrink = shrinkRatio(form.shrink, base.shrink);
  const grow = decimal(form.grow);
  if (shrink === null || grow === null || !(shrink > 0 && shrink < 1 && grow > 1 && Number.isFinite(grow))) {
    errors.ratio = "refresh.err.ratio";
  }
  const widest4 = whole(form.widest4);
  const widest6 = whole(form.widest6);
  if (!within(widest4, 0, 32) || !within(widest6, 0, 128)) errors.widest = "refresh.err.widest";
  const keepDays = whole(form.keepDays);
  if (!within(keepDays, 0, U32)) errors.keepDays = "refresh.err.whole";
  const keepCount = whole(form.keepCount);
  if (!within(keepCount, 1, Number.MAX_SAFE_INTEGER)) errors.keepCount = "refresh.err.int";
  if (Object.keys(errors).length) return { ok: false, errors };
  return {
    ok: true,
    value: {
      ...base,
      ttl_min: ttlMin!,
      ttl_max: ttlMax!,
      list_minutes: list!,
      stale_after: stale!,
      shrink: shrink!,
      grow: grow!,
      widest_v4: widest4!,
      widest_v6: widest6!,
      keep_days: keepDays!,
      keep_count: keepCount!,
    },
  };
}

/** What the server says about refused settings, with the field it belongs to. */
const SERVER_TEXTS: Record<string, { field: SettingsField; key: Key }> = {
  "60 ≤ ttl_min ≤ ttl_max ≤ 86400": { field: "ttl", key: "refresh.err.ttl" },
  "list_minutes: 5–1440": { field: "list", key: "refresh.err.list" },
  "0 < shrink < 1 < grow": { field: "ratio", key: "refresh.err.ratio" },
  "widest_v4 ≤ 32, widest_v6 ≤ 128": { field: "widest", key: "refresh.err.widest" },
  "keep_count ≥ 1": { field: "keepCount", key: "refresh.err.int" },
  [SERVER_RU.tooManyResolvers]: { field: "resolvers", key: "settings.err.resolversMany" },
};

/** The field a refused save belongs to, with the text key to show; `null` when the text is not known. */
export function serverSettingsError(error: unknown): { field: SettingsField; key: Key } | null {
  if (!(error instanceof ApiError) || (error.status !== 400 && error.status !== 422)) return null;
  const known = SERVER_TEXTS[error.detail];
  return known ?? null;
}
