// Drag geometry (M11): the columns and where a dragged port or card may land.
// Coordinates are board coordinates, as in edges.ts.

import type { Rect } from "./edges";
import type { Column } from "../model/model";

export type Point = { x: number; y: number };

/**
 * The map is one list at this width or narrower. The CSS breakpoints
 * (`@media (max-width: 900px)`) repeat the number: keep them equal.
 */
export const NARROW_PX = 900;
/** A touch drag of a card starts after the finger rests this long... */
export const LONG_PRESS_MS = 300;
/** ...and moves no farther than this meanwhile; farther is a scroll. */
export const TOUCH_SLOP = 8;

const inside = (r: Rect, p: Point) => p.x >= r.x && p.x <= r.x + r.w && p.y >= r.y && p.y <= r.y + r.h;

/** The card of `column` under `at`; `null` for none. */
export function cardIn(
  column: Column | null,
  at: Point,
  cards: { key: string; column: Column; rect: Rect }[],
): string | null {
  return cards.find((c) => c.column === column && inside(c.rect, at))?.key ?? null;
}

/** Where a card dragged to height `y` goes among the other cards of its column. */
export function insertIndex(y: number, others: Rect[]): number {
  return others.filter((r) => r.y + r.h / 2 < y).length;
}

/** Ports and drag are off on narrow screens, where the map is one column. */
export function narrow(): boolean {
  return window.innerWidth <= NARROW_PX;
}
