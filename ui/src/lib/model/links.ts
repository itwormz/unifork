// The links of the map (model B): who → where is a destination's `groups`,
// where → via its ordered `exits`. What is drawn, what is refused, and the
// edits of a destination's routing body.

import type { Key } from "../i18n";
import { carrier, columnOf, current, destinationKey, exitColor, exitKey, groupKey, INACTIVE } from "./model";
import type { DestinationEntry, Model, RoutingBody } from "../server/types";

export { carrier };

/** A link of one destination: a group (who → where) or an exit (where → via). */
export type Connection = { destination: number; group?: number; exit?: string };
/** What is selected on the map: a card, or a link. */
export type Selection = { kind: "card"; key: string } | { kind: "link"; link: Connection };

export type Link = {
  from: string;
  to: string;
  conn: Connection;
  color: string;
  /** An exit that waits for the carrying one to fail: drawn dashed. */
  standby: boolean;
  /** 1…n by the destination's exits when it has two or more, else `null`. */
  order: number | null;
  /** The destination has a Kill Switch. One link of the destination
   * carries the mark: the carrying exit's, else the first. */
  shield: boolean;
  /** The destination has unapplied changes. */
  draft: boolean;
};

/** `group:3>destination:5` or `destination:5>exit:abc`: one key per link. */
export function linkKey(conn: Connection): string {
  const here = destinationKey(conn.destination);
  return conn.group !== undefined ? `${groupKey(conn.group)}>${here}` : `${here}>${exitKey(conn.exit ?? "")}`;
}

/**
 * Every link as drawn, from each destination's value on the map (the draft
 * over the applied one). Grey when the destination does not run: switched off,
 * without a known group or without a known exit.
 */
export function links(m: Model): Link[] {
  const groups = new Set(m.groups.map(current).flatMap((g) => (g ? [g.id] : [])));
  return m.destinations.flatMap((entry) => {
    const d = current(entry);
    if (!d) return [];
    const known = (id: string) => m.exits.some((e) => e.id === id);
    const carrying = carrier(m, entry);
    const active = d.enabled && d.groups.some((g) => groups.has(g)) && carrying !== null;
    const shielded = d.kill_switch;
    // Every exit link leaves the same point of the destination card, so a
    // shield on each of them would stack.
    const shieldExit = carrying !== null && d.exits.includes(carrying) ? carrying : d.exits[0];
    const draft = entry.draft !== null;
    const make = (from: string, to: string, conn: Connection, color: string, extra: Partial<Link> = {}): Link => ({
      from,
      to,
      conn,
      color,
      standby: false,
      order: null,
      shield: false,
      draft,
      ...extra,
    });
    const via = active && carrying ? exitColor(m, carrying) : INACTIVE;
    return [
      ...d.groups.map((g) => make(groupKey(g), destinationKey(d.id), { destination: d.id, group: g }, via)),
      ...d.exits.map((e, i) =>
        make(destinationKey(d.id), exitKey(e), { destination: d.id, exit: e }, active && known(e) ? exitColor(m, e) : INACTIVE, {
          standby: carrying !== null && e !== carrying,
          order: d.exits.length >= 2 ? i + 1 : null,
          shield: shielded && e === shieldExit,
        }),
      ),
    ];
  });
}

/** Keys of the links to draw bright: those of a selected card, or the selected link; `null` when nothing is selected. */
export function litBy(sel: Selection | null, all: Link[]): Set<string> | null {
  if (!sel) return null;
  if (sel.kind === "link") return new Set([linkKey(sel.link)]);
  return new Set(all.filter((l) => l.from === sel.key || l.to === sel.key).map((l) => linkKey(l.conn)));
}

/** Why `conn` may not be added to the destination; `null` when it may. */
export function linkRefusal(m: Model, entry: DestinationEntry, conn: Connection): Key | null {
  if (entry.draft === "Delete") return "map.refuse.deleted";
  const d = current(entry);
  if (!d) return null;
  if (d.read_only) return "map.refuse.readOnly";
  if (conn.group !== undefined) return d.groups.includes(conn.group) ? "map.refuse.duplicate" : null;
  if (conn.exit === undefined) return null;
  if (d.exits.includes(conn.exit)) return "map.refuse.duplicate";
  const wan = (id: string) => m.exits.find((e) => e.id === id)?.kind === "Wan";
  if (wan(conn.exit)) return d.exits.length > 0 ? "map.refuse.wanSecond" : null;
  return d.exits.some(wan) ? "map.refuse.vpnToWan" : null;
}

/** The link a port dropped on `toKey` makes: group → destination or destination → exit; `null` otherwise. */
export function connection(fromKey: string, toKey: string): Connection | null {
  const id = (key: string) => key.slice(key.indexOf(":") + 1);
  const [from, to] = [columnOf(fromKey), columnOf(toKey)];
  if (from === "who" && to === "where") return { destination: Number(id(toKey)), group: Number(id(fromKey)) };
  if (from === "where" && to === "via") return { destination: Number(id(fromKey)), exit: id(toKey) };
  return null;
}

/** A copy that shares no array with `b`. */
export const copy = (b: RoutingBody): RoutingBody => ({
  groups: [...b.groups],
  exits: [...b.exits],
  enabled: b.enabled,
  kill_switch: b.kill_switch,
});

/**
 * The body with the link added: a group joins its groups, an exit goes last.
 * `null` when the link is already there. Nothing else is checked here: see
 * `linkRefusal`, and the server refuses what it does not allow.
 */
export function withLink(b: RoutingBody, c: Connection): RoutingBody | null {
  if (c.group !== undefined) return b.groups.includes(c.group) ? null : { ...copy(b), groups: [...b.groups, c.group] };
  if (c.exit !== undefined) return b.exits.includes(c.exit) ? null : { ...copy(b), exits: [...b.exits, c.exit] };
  return null;
}

/** The body without the link; `null` when it is not there. */
export function withoutLink(b: RoutingBody, c: Connection): RoutingBody | null {
  if (c.group !== undefined) return b.groups.includes(c.group) ? { ...copy(b), groups: b.groups.filter((g) => g !== c.group) } : null;
  if (c.exit !== undefined) return b.exits.includes(c.exit) ? { ...copy(b), exits: b.exits.filter((e) => e !== c.exit) } : null;
  return null;
}

/** The body with link `from` replaced by `to` on the same position; `null` for another kind, a missing `from` or a `to` already there. */
export function relinked(b: RoutingBody, from: Connection, to: Connection): RoutingBody | null {
  if (from.group !== undefined && to.group !== undefined) {
    const at = b.groups.indexOf(from.group);
    if (at < 0 || from.group === to.group || b.groups.includes(to.group)) return null;
    return { ...copy(b), groups: b.groups.map((g, i) => (i === at ? to.group! : g)) };
  }
  if (from.exit !== undefined && to.exit !== undefined) {
    const at = b.exits.indexOf(from.exit);
    if (at < 0 || from.exit === to.exit || b.exits.includes(to.exit)) return null;
    return { ...copy(b), exits: b.exits.map((e, i) => (i === at ? to.exit! : e)) };
  }
  return null;
}

/** The body with `exit` moved to position `index` (counted in the new list, clamped); `null` when it stays. */
export function reordered(b: RoutingBody, exit: string, index: number): RoutingBody | null {
  const from = b.exits.indexOf(exit);
  if (from < 0) return null;
  const to = Math.min(Math.max(index, 0), b.exits.length - 1);
  if (to === from) return null;
  const exits = b.exits.filter((e) => e !== exit);
  exits.splice(to, 0, exit);
  return { ...copy(b), exits };
}
