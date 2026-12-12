// Links on the map: a port pulled towards the next column (or clicked, then
// followed by the pointer), an end of a link grabbed and moved, a link
// removed. One save at a time; what is refused is said in a hint line.

import { type saveRouting } from "../server/api";
import { cardIn, type Point } from "./drag";
import { edgePath, type Rect } from "./edges";
import { t, type Key, type Wording } from "../i18n";
import { connection, linkKey, linkRefusal, relinked, withLink, withoutLink, type Connection } from "../model/links";
import { columnOf, current, destinationKey, nextColumn, type Column } from "../model/model";
import { saveRoutingEdit } from "../model/routing";
import { routingLock } from "../model/savelock.svelte";
import type { DestinationEntry, Model, RoutingBody } from "../server/types";

/** A pointer moved less than this far has only pressed. */
const SLOP = 4;
/** How long a hint stays. */
const HINT_MS = 5000;

/**
 * A link being made or moved. `anchor` is the card the line stays on, and
 * `column` the one whose cards may take the drop. `following`: the port was
 * only clicked, so the line follows the pointer until the next click.
 */
type Drag = {
  pointer: number | null;
  anchor: string;
  column: Column;
  /** The link whose end is moved; `undefined` for a new link. */
  grabbed?: Connection;
  start: Point;
  at: Point;
  /** The card under the pointer, and the same when it may take the drop. */
  over: string | null;
  target: string | null;
  following: boolean;
};

interface Deps {
  model: () => Model;
  rects: () => Record<string, Rect>;
  point: (e: PointerEvent) => Point;
  api: () => { saveRouting: typeof saveRouting };
  /** The model changed on the server: read it again. */
  changed: () => Promise<boolean> | void;
  /** Whether the drawer holds unsaved edits of this destination: the map must not edit its links meanwhile (S6). */
  panelDirty?: (id: number) => boolean;
}

const idOf = (key: string) => key.slice(key.indexOf(":") + 1);

export class LinkDrag {
  drag = $state<Drag | null>(null);
  hint = $state<Wording | null>(null);
  /** Keys of the links whose removal is being saved: the map hides them at once. */
  removing = $state(new Set<string>());
  private timer: ReturnType<typeof setTimeout> | undefined;
  /** The map is gone: a save that finishes late says nothing. */
  private destroyed = false;
  private deps: Deps;

  constructor(deps: Deps) {
    this.deps = deps;
  }

  /** Keys of the cards that may take the drop now; `null` while nothing is dragged. */
  ok = $derived.by(() => {
    const d = this.drag;
    if (!d) return null;
    return new Set(Object.keys(this.deps.rects()).filter((k) => columnOf(k) === d.column && this.refusal(d, k) === null));
  });

  /** The line being drawn, as an SVG path; `null` when none. */
  path = $derived.by(() => {
    const d = this.drag;
    const rects = this.deps.rects();
    if (!d || !rects[d.anchor]) return null;
    const end = (d.target && rects[d.target]) || { ...d.at, w: 0, h: 0 };
    return d.grabbed?.group !== undefined ? edgePath(end, rects[d.anchor]) : edgePath(rects[d.anchor], end);
  });

  /** The line is being drawn, or in the hand, and not just pressed: the board shows it so. */
  get active(): boolean {
    const d = this.drag;
    return d !== null && (d.following || Math.hypot(d.at.x - d.start.x, d.at.y - d.start.y) > SLOP);
  }

  say(w: Wording) {
    if (this.destroyed) return;
    clearTimeout(this.timer);
    this.hint = w;
    this.timer = setTimeout(() => this.closeHint(), HINT_MS);
  }

  closeHint() {
    clearTimeout(this.timer);
    this.hint = null;
  }

  destroy() {
    this.destroyed = true;
    clearTimeout(this.timer);
  }

  private tell(key: Key) {
    this.say(() => t(key));
  }

  /** Whether an action may start; says why not. */
  private free(): boolean {
    if (routingLock.busy) this.tell("map.refuse.busy");
    else if (routingLock.stale) this.tell("map.refuse.stale");
    return !routingLock.busy && !routingLock.stale;
  }

  private entry(id: number): DestinationEntry | undefined {
    return this.deps.model().destinations.find((s) => current(s)?.id === id);
  }

  /** Why the card `key` may not take the drop; `null` when it may. */
  private refusal(d: Drag, key: string): Key | null {
    const m = this.deps.model();
    if (!d.grabbed) {
      const conn = connection(d.anchor, key);
      const entry = conn && this.entry(conn.destination);
      return conn && entry ? linkRefusal(m, entry, conn) : null;
    }
    const entry = this.entry(d.grabbed.destination);
    const body = entry && current(entry);
    const rest = body && withoutLink(body, d.grabbed);
    if (!entry || !body || !rest) return null;
    const to: Connection =
      d.grabbed.group !== undefined
        ? { destination: body.id, group: Number(idOf(key)) }
        : { destination: body.id, exit: idOf(key) };
    // The end being moved leaves first, so the exit it held does not count against the new one.
    return linkRefusal(m, { ...entry, draft: { Upsert: { ...body, ...rest } } }, to) ?? this.locked(entry);
  }

  private locked(entry: DestinationEntry): Key | null {
    if (entry.draft === "Delete") return "map.refuse.deleted";
    if (current(entry)?.read_only) return "map.refuse.readOnly";
    const id = current(entry)?.id;
    return id !== undefined && this.deps.panelDirty?.(id) ? "map.refuse.dirty" : null;
  }

  private begin(e: PointerEvent, anchor: string, column: Column, grabbed?: Connection) {
    // A clicked port is followed: this press is the click that ends it, and the same link goes on.
    if (this.drag?.following) return;
    if (!this.free()) return;
    this.closeHint();
    const at = this.deps.point(e);
    this.drag = { pointer: e.pointerId, anchor, column, grabbed, start: at, at, over: null, target: null, following: false };
  }

  /** A port was pressed: a link to the next column starts. */
  press(key: string, e: PointerEvent) {
    const column = nextColumn(columnOf(key)!);
    if (column) this.begin(e, key, column);
  }

  /** The handle of a link's loose end was pressed: that end is moved. */
  grab(link: Connection, e: PointerEvent) {
    this.begin(e, destinationKey(link.destination), link.group !== undefined ? "who" : "via", link);
  }

  private aim(d: Drag, at: Point) {
    const rects = this.deps.rects();
    const all = Object.entries(rects).flatMap(([key, rect]) => {
      const column = columnOf(key);
      return column ? [{ key, column, rect }] : [];
    });
    d.at = at;
    const over = cardIn(d.column, at, all);
    if (over === d.over) return;
    d.over = over;
    // Hovering a refused card says why; it is no target.
    const why = over && this.refusal(d, over);
    if (why) this.tell(why);
    d.target = over && !why ? over : null;
  }

  move(e: PointerEvent) {
    const d = this.drag;
    if (d && (d.following || d.pointer === e.pointerId)) this.aim(d, this.deps.point(e));
  }

  /** The pointer of the drag was released. */
  release(e: PointerEvent) {
    const d = this.drag;
    if (!d || d.following || d.pointer !== e.pointerId) return;
    this.aim(d, this.deps.point(e));
    const at = d.at;
    const target = d.target;
    if (target) this.drop(d, target);
    else if (d.over) {
      // Over a refused card the hint may have run out since the pointer came: say why again.
      const why = this.refusal(d, d.over);
      if (why) this.tell(why);
    } else if (!d.grabbed && Math.hypot(at.x - d.start.x, at.y - d.start.y) <= SLOP) {
      // Only a click on the port: the line keeps following the pointer.
      d.following = true;
      d.pointer = null;
      return;
    }
    this.drag = null;
  }

  /** A click while a clicked port is followed; `true` when it was taken. */
  click(e: MouseEvent): boolean {
    const d = this.drag;
    if (!d?.following) return false;
    const el = e.target instanceof Element ? e.target : null;
    const key = el?.closest<HTMLElement>("[data-key]")?.dataset.key ?? null;
    if (key === d.anchor && el?.closest(".port")) return true;
    this.drag = null;
    if (key && columnOf(key) === d.column) {
      const why = this.refusal(d, key);
      if (why) this.tell(why);
      else this.drop(d, key);
    }
    return true;
  }

  cancel() {
    this.drag = null;
  }

  private drop(d: Drag, key: string) {
    if (!d.grabbed) {
      const conn = connection(d.anchor, key);
      if (conn) void this.add(conn);
      return;
    }
    const from = d.grabbed;
    void this.relink(from, from.group !== undefined ? { ...from, group: Number(idOf(key)) } : { ...from, exit: idOf(key) });
  }

  private add(conn: Connection) {
    return this.save(conn.destination, (b) => withLink(b, conn));
  }

  private relink(from: Connection, to: Connection) {
    return this.save(from.destination, (b) => relinked(b, from, to));
  }

  /** Removes the link; asks nothing, it is a draft. The line goes away at once and comes back if the save fails. */
  async remove(conn: Connection) {
    const key = linkKey(conn);
    this.removing = new Set(this.removing).add(key);
    try {
      // `save` resolves only after the new model has arrived, so the line stays hidden until then.
      await this.save(conn.destination, (b) => withoutLink(b, conn));
    } finally {
      const next = new Set(this.removing);
      next.delete(key);
      this.removing = next;
    }
  }

  /** One save at a time, shared with the drawer; the lock is held until the model is read again. `true` when it went through. */
  private async save(id: number, edit: (b: RoutingBody) => RoutingBody | null): Promise<boolean> {
    if (!this.free()) return false;
    const entry = this.entry(id);
    if (!entry) return false;
    const locked = this.locked(entry);
    if (locked) {
      this.tell(locked);
      return false;
    }
    this.closeHint();
    const r = await saveRoutingEdit(entry, edit, { api: this.deps.api(), changed: this.deps.changed });
    if (r.error) this.say(() => r.error!);
    return r.saved;
  }
}
