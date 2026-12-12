// Dragging a card by its body within its column (G2), and the order it saves.
// Runes module: the state is reactive, `Map.svelte` reads it and forwards pointer events.

import { tick } from "svelte";
import { LONG_PRESS_MS, TOUCH_SLOP, insertIndex, narrow, type Point } from "./drag";
import { columnOf, type Column } from "../model/model";
import type { Rect } from "./edges";
import { applyOrder, loadOrder, move, reordered, resetColumn, saveOrder } from "./order";

export type OrderDrag = {
  pointer: number;
  key: string;
  column: Column;
  start: Point;
  at: Point;
  /** The card where it stood when pressed. */
  origin: Rect;
  slots: Rect[];
  /** The column's order when pressed, and the order in progress. */
  initial: string[];
  keys: string[];
  moved: boolean;
  /** A touch has rested long enough to lift the card; a mouse is armed from the start. */
  armed: boolean;
  /** The pointer is still within the column's width. */
  inside: boolean;
};

type Cards = Record<Column, { key: string }[]>;

export interface Env {
  /** Cards of each column in model order. */
  cols: () => Cards;
  rects: () => Record<string, Rect>;
  point: (e: PointerEvent) => Point;
  /** The board the cards are on; `undefined` before it is mounted. */
  board: () => HTMLElement | undefined;
}

export class CardDrag {
  drag = $state<OrderDrag | null>(null);
  order = $state(loadOrder());
  /**
   * A card was dragged since the last press: the click that ends it, however
   * late (touch) and even after Escape, neither selects nor deselects.
   */
  #dragged = false;
  #env: Env;
  #press: ReturnType<typeof setTimeout> | undefined;
  /** Stops the page scrolling under a lifted card; set from a touch press, blocks once armed. */
  #block: ((e: Event) => void) | undefined;

  /** Set by `destroy`: the map is gone, so nothing is armed or focused any more. */
  #destroyed = false;

  /** Call during component setup: a poll that changed the cards under a drag ends it, and unmounting ends everything. */
  constructor(env: Env) {
    this.#env = env;
    $effect(() => {
      void this.#env.cols();
      this.check();
    });
    $effect(() => () => this.destroy());
  }

  /** The map unmounts: the press timer and the scroll block must not outlive it. */
  destroy() {
    this.#destroyed = true;
    this.cancel();
  }

  /** Puts keyboard focus on the card's face, the element the keyboard reaches. */
  #focus(key: string) {
    const card = [...(this.#env.board()?.querySelectorAll<HTMLElement>("[data-key]") ?? [])].find((el) => el.dataset.key === key);
    card?.querySelector<HTMLElement>(".face")?.focus();
  }

  #arrange<T extends { key: string }>(c: Column, cards: T[]): T[] {
    return applyOrder(cards, this.drag?.column === c ? this.drag.keys : this.order[c]);
  }

  /** The cards of each column in the order to show: the one in progress while dragging. */
  shown<T extends { key: string }>(cols: Record<Column, T[]>): Record<Column, T[]> {
    return { who: this.#arrange("who", cols.who), where: this.#arrange("where", cols.where), via: this.#arrange("via", cols.via) };
  }

  reordered = (c: Column) => reordered(this.#env.cols()[c], this.order[c]);

  lifted = (c: Column) => (this.drag?.moved && this.drag.column === c ? { key: this.drag.key, height: this.drag.origin.h } : null);

  /** The drag `e` belongs to; `null` for none or another pointer. */
  ours = (e: PointerEvent) => (this.drag && this.drag.pointer === e.pointerId ? this.drag : null);

  /** The click after a drag is not a click: `true` once, and the flag is cleared. */
  consumeClick(): boolean {
    const was = this.#dragged;
    this.#dragged = false;
    return was;
  }

  /** The next press or key starts afresh. */
  forget() {
    this.#dragged = false;
  }

  #save(c: Column, keys: string[]) {
    this.order = { ...this.order, [c]: keys };
    saveOrder(this.order);
  }

  reset(c: Column) {
    this.order = resetColumn(this.order, c);
    saveOrder(this.order);
  }

  cancel() {
    this.#settle();
    this.drag = null;
  }

  /** The press timer and the scroll block end with the drag. */
  #settle() {
    clearTimeout(this.#press);
    this.#press = undefined;
    if (this.#block) window.removeEventListener("touchmove", this.#block);
    this.#block = undefined;
  }

  #arm() {
    this.#press = undefined;
    if (!this.drag) return;
    this.drag.armed = true;
  }

  /** A poll changed which cards the column has: the slots measured and the order in progress no longer fit it. */
  #outdated(d: OrderDrag): boolean {
    const now = this.#env.cols()[d.column].map((x) => x.key);
    return now.length !== d.initial.length || now.some((k) => !d.initial.includes(k));
  }

  /** Called when the model changes: a drag over cards that are gone ends. */
  check() {
    if (this.drag && this.#outdated(this.drag)) this.cancel();
  }

  start(key: string, e: PointerEvent, shown: Record<Column, { key: string }[]>) {
    const origin = this.#env.rects()[key];
    if (!e.isPrimary || e.button !== 0 || narrow() || !origin) return;
    const column = columnOf(key)!;
    const keys = shown[column].map((c) => c.key);
    // Slots are measured once: the list reorders under the pointer while it moves.
    const rects = this.#env.rects();
    const slots = keys.flatMap((k) => (k !== key && rects[k] ? [rects[k]] : []));
    const at = this.#env.point(e);
    // A finger may be scrolling: the card lifts once it has rested a moment.
    const armed = e.pointerType !== "touch" && e.pointerType !== "pen";
    this.#settle();
    this.drag = { pointer: e.pointerId, key, column, start: at, at, origin, slots, initial: keys, keys, moved: false, armed, inside: true };
    if (!armed) {
      this.#press = setTimeout(() => this.#arm(), LONG_PRESS_MS);
      // Registered with the press: a listener added mid-gesture is not
      // honoured by browsers for the touch already in progress.
      this.#block = (ev) => {
        if (this.drag?.armed) ev.preventDefault();
      };
      window.addEventListener("touchmove", this.#block, { passive: false });
    }
  }

  moveTo(e: PointerEvent) {
    const d = this.ours(e);
    if (!d) return;
    const at = this.#env.point(e);
    d.at = at;
    if (!d.armed) {
      if (Math.hypot(at.x - d.start.x, at.y - d.start.y) > TOUCH_SLOP) this.cancel();
      return;
    }
    if (this.#outdated(d)) return this.cancel();
    if (!d.moved && Math.hypot(at.x - d.start.x, at.y - d.start.y) <= 4) return;
    d.moved = true;
    this.#dragged = true;
    // Leaving the column ahead of the drop shows the card back in its place.
    d.inside = at.x >= d.origin.x && at.x <= d.origin.x + d.origin.w;
    const c = d.column;
    d.keys = d.inside ? move(this.order[c], this.#env.cols()[c].map((x) => x.key), d.key, insertIndex(at.y, d.slots)) : d.initial;
  }

  /** The release: saves the new order when the card was dropped within its column. */
  end(e: PointerEvent) {
    const d = this.ours(e);
    if (!d) return;
    this.cancel();
    if (d.moved && d.inside && !this.#outdated(d) && d.keys.some((k, i) => k !== d.initial[i])) {
      this.#save(d.column, d.keys);
      // The card was swapped for a slot and back: its new element is there after the update.
      void tick().then(() => this.#destroyed || this.#focus(d.key));
    }
  }

  /** Alt+Up / Alt+Down on the selected card: one place up or down. */
  step(key: string, delta: -1 | 1, shown: Record<Column, { key: string }[]>) {
    if (this.drag) return;
    const c = columnOf(key)!;
    const at = shown[c].findIndex((x) => x.key === key);
    if (at + delta < 0 || at + delta >= shown[c].length) return;
    this.#save(c, move(this.order[c], this.#env.cols()[c].map((x) => x.key), key, at + delta));
  }
}
