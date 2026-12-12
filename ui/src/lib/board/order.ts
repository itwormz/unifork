// Card order of this browser (V1): saved per column in localStorage. Cards the
// saved order does not know follow in model order; without storage the model
// order applies.

import type { Column } from "../model/model";
import { loadPref, savePref } from "../prefs/prefs";

export type Order = Record<Column, string[]>;

const COLUMNS: Column[] = ["who", "where", "via"];
const KEY = "order";

/** `cards` in the saved order; cards it does not name follow in their own order. */
export function applyOrder<T extends { key: string }>(cards: T[], saved: string[]): T[] {
  const byKey = new Map(cards.map((c) => [c.key, c]));
  const first = [...new Set(saved)].flatMap((k) => byKey.get(k) ?? []);
  const placed = new Set(first.map((c) => c.key));
  return [...first, ...cards.filter((c) => !placed.has(c.key))];
}

/**
 * The order to save after `key` moves to position `to` of its column; `keys`
 * are the column's cards in model order. Keys no longer shown are dropped.
 */
export function move(saved: string[], keys: string[], key: string, to: number): string[] {
  const rest = applyOrder(
    keys.map((k) => ({ key: k })),
    saved,
  )
    .map((c) => c.key)
    .filter((k) => k !== key);
  rest.splice(Math.min(Math.max(to, 0), rest.length), 0, key);
  return rest;
}

/** Whether the saved order of a column changes how `cards` show: only then a reset has something to do. */
export function reordered<T extends { key: string }>(cards: T[], saved: string[]): boolean {
  return applyOrder(cards, saved).some((c, i) => c.key !== cards[i].key);
}

/** `order` with column `c` back in model order; the other columns keep theirs. */
export const resetColumn = (order: Order, c: Column): Order => ({ ...order, [c]: [] });

export const emptyOrder = (): Order => ({ who: [], where: [], via: [] });

/** The saved order; whatever storage holds that is not a list of keys is ignored. */
export function loadOrder(): Order {
  const raw = loadPref<unknown>(KEY, null);
  const out = emptyOrder();
  if (raw && typeof raw === "object") {
    for (const c of COLUMNS) {
      const list = (raw as Record<string, unknown>)[c];
      if (Array.isArray(list)) out[c] = list.filter((k): k is string => typeof k === "string");
    }
  }
  return out;
}

export function saveOrder(order: Order): void {
  savePref(KEY, order);
}
