// What the map shows, derived from the model: cards per column and arrows.

import { plural, t, words } from "../i18n";
import type { Destination, DestinationEntry, Exit, ExitKind, Group, Model, Network, Stored } from "../server/types";

/** Exit colours by exit order (WAN excluded), from the legacy map. */
export const PALETTE = ["#6096ff", "#ac89fa", "#32ad91", "#d49652", "#7594aa"];
/** The direct route through the WAN. */
export const DIRECT = "#8190a6";
/** A segment of a destination that does not run; the grey is a theme token. */
export const INACTIVE = "var(--inactive-line)";

export type Tone = "normal" | "warn" | "muted";

export type CardView = {
  /** `group:1`, `destination:2`, `exit:wg0`. */
  key: string;
  title: string;
  subtitle: string;
  /** A line under the subtitle: the exit's flag and public IP once checked. */
  detail?: string;
  draft: boolean;
  tone: Tone;
  badges: string[];
  /** Warnings shown as badges of their own colour: an overlap with another destination. */
  alerts?: string[];
  /** Left stripe: the colour of the card's exit; `null` for none. */
  color: string | null;
};

/** The map's columns, left to right: who → where → via. */
export type Column = "who" | "where" | "via";

const COLUMN_OF_KIND: Record<string, Column> = { group: "who", destination: "where", exit: "via" };
/** The only column a port may be dropped on: the next one to the right. */
const NEXT: Record<Column, Column | null> = { who: "where", where: "via", via: null };

/** The column of a card key (`group:1` → `who`); `null` for anything else. */
export function columnOf(key: string): Column | null {
  return COLUMN_OF_KIND[key.slice(0, key.indexOf(":"))] ?? null;
}

/** The column right of `from`; `null` for the last one. */
export const nextColumn = (from: Column): Column | null => NEXT[from];

export const groupKey = (id: number) => `group:${id}`;
export const destinationKey = (id: number) => `destination:${id}`;
export const exitKey = (id: string) => `exit:${id}`;

/** The value the map shows: the draft over the applied one. */
export function current<T>(s: Stored<T>): T | null {
  return s.draft && s.draft !== "Delete" ? s.draft.Upsert : s.applied;
}

/** Why a destination stays out of the router: a link is missing on the map value. */
export type InertReason = "noGroups" | "noExits";

/**
 * Why the destination will not become a router rule (the server needs at
 * least one group and one exit); `null` when it has both or is marked for
 * deletion — then the absence is the point, not a trap.
 */
export function inertReason(entry: DestinationEntry): InertReason | null {
  if (entry.draft === "Delete") return null;
  const d = current(entry);
  if (!d) return null;
  if (d.groups.length === 0) return "noGroups";
  if (d.exits.length === 0) return "noExits";
  return null;
}

/** The exit's name on the map: the UniFork label wins over the router's name. */
export const exitTitle = (e: Exit) => e.label || e.name;

/** The flag emoji of a two-letter ISO country code; `""` for anything else. */
export function flag(iso: string | null): string {
  if (!iso || !/^[A-Za-z]{2}$/.test(iso)) return "";
  return [...iso.toUpperCase()].map((c) => String.fromCodePoint(0x1f1e6 + c.charCodeAt(0) - 65)).join("");
}

/** A destination as drawn, from its value on the map (the draft over the applied one). */
type RoutingView = { d: Destination; active: boolean; carrier: Exit | undefined; draft: boolean };

/**
 * The exit that carries the destination's traffic, by its listed exits (the
 * draft over the applied ones) the router has: the rule's exit while it is
 * listed and connected, else the first connected one, else the first; `null`
 * when none is listed.
 */
export function carrier(m: Model, entry: DestinationEntry): string | null {
  const d = current(entry);
  const listed = d ? d.exits.flatMap((id) => m.exits.find((e) => e.id === id) ?? []) : [];
  const active = listed.find((e) => e.id === entry.active_exit && e.status === "Connected");
  return (active ?? listed.find((e) => e.status === "Connected") ?? listed[0])?.id ?? null;
}

/**
 * Destinations as drawn. Active means enabled, with a group and an exit the
 * router has; a switched-off exit does not grey the arrows, only its own card.
 */
function routingViews(m: Model): RoutingView[] {
  const groups = new Set(m.groups.map(current).flatMap((g) => (g ? [g.id] : [])));
  return m.destinations.flatMap((entry) => {
    const d = current(entry);
    if (!d) return [];
    const listed = d.exits.flatMap((id) => m.exits.find((e) => e.id === id) ?? []);
    const active = d.enabled && d.groups.some((g) => groups.has(g)) && listed.length > 0;
    const carrying = carrier(m, entry);
    return [{ d, active, carrier: listed.find((e) => e.id === carrying), draft: entry.draft !== null }];
  });
}

const offMark = (v: RoutingView) =>
  !v.active ? ` ${t("model.off")}` : v.carrier?.enabled === false ? ` ${t("model.exitOff")}` : "";

export function exitColor(m: Model, exitId: string): string {
  const exit = m.exits.find((e) => e.id === exitId);
  if (!exit) return INACTIVE;
  if (exit.kind === "Wan") return DIRECT;
  const i = m.exits.filter((e) => e.kind !== "Wan").indexOf(exit);
  return PALETTE[i % PALETTE.length];
}

/** The colour of a destination's group arrows and stripe: its carrying exit's, grey when it does not run. */
const routingColor = (m: Model, v: RoutingView) => (v.active && v.carrier ? exitColor(m, v.carrier.id) : INACTIVE);

/** Card names; `pick` chooses which state of a group or destination names it. */
function cardNames(m: Model, pick: <T>(s: Stored<T>) => T | null = current): (key: string) => string {
  const names: Record<string, string> = {};
  for (const g of m.groups.map(pick)) if (g) names[groupKey(g.id)] = g.name;
  for (const d of m.destinations.map(pick)) if (d) names[destinationKey(d.id)] = d.name;
  for (const e of m.exits) names[exitKey(e.id)] = exitTitle(e);
  return (key) => names[key] ?? "—";
}

/** A journal object (`destination:5`, `exit:wg0`, `router`) by name. */
/** The plan item, and journal object, of the local settings (also named in queue.ts). */
export const SETTINGS_ITEM = "settings:portable";

export const objectTitle = (m: Model, object: string): string =>
  object === "router"
    ? t("events.router")
    : object === SETTINGS_ITEM
      ? t("transfer.localSettings")
      : cardNames(m)(object);

/** Each destination by its name, marked when it is off. */
export function destinationTitles(m: Model): Record<number, string> {
  const out: Record<number, string> = {};
  for (const v of routingViews(m)) out[v.d.id] = v.d.name + offMark(v);
  return out;
}

/** A destination's title, or its number when the model has no title for it. */
export const destinationName = (id: number, titles: Record<number, string>): string =>
  titles[id] ?? t("common.number", { id });

/** Draft marks and the muted tone shared by groups and destinations. */
function stored(s: Stored<unknown>, off: boolean) {
  const badges =
    s.draft === null ? [] : s.draft === "Delete" ? [t("badge.draft"), t("badge.delete")] : [t("badge.draft")];
  const tone: Tone = s.draft === "Delete" || off ? "muted" : "normal";
  return { draft: s.draft !== null, badges, tone };
}

function groupSubtitle(members: Group["members"], networks: readonly Pick<Network, "id" | "name">[]): string {
  if (members === "All") return t("model.allDevices");
  const networkCount = members.Some.networks.length;
  const deviceCount = members.Some.devices.length;
  if (networkCount === 1 && deviceCount === 0) {
    const name = networks.find((network) => network.id === members.Some.networks[0])?.name;
    if (name) return t("model.namedNetwork", { name });
  }

  const parts: string[] = [];
  if (networkCount > 0) parts.push(`${networkCount} ${plural(networkCount, words.network)}`);
  if (deviceCount > 0) parts.push(`${deviceCount} ${plural(deviceCount, words.device)}`);
  return parts.length > 0 ? parts.join(" · ") : t("model.noMembers");
}

function groupCard(s: Stored<Group>, g: Group, views: RoutingView[], subtitle: string): CardView {
  const key = groupKey(g.id);
  const mine = views.filter((v) => v.d.groups.includes(g.id));
  const { draft, badges, tone } = stored(s, mine.length > 0 && mine.every((v) => !v.active));
  return { key, title: g.name, subtitle, draft, tone, badges, color: null };
}

function destinationSubtitle(d: Destination, entry: DestinationEntry): string {
  switch (d.kind) {
    case "Addresses":
      return `IP · ${entry.addresses.length}`;
    case "Domains":
      return t("model.domains", { n: d.domains.length });
    case "RouterDomains":
      return d.domains.length === 1 ? t("model.routerDomain") : t("model.routerDomains", { n: d.domains.length });
    case "List":
      return t("model.list", { n: entry.addresses.length });
    case "Everything":
      return t("model.everything");
  }
}

function destinationCard(m: Model, entry: DestinationEntry, d: Destination, v: RoutingView): CardView {
  const key = destinationKey(d.id);
  const linked = d.groups.length + d.exits.length > 0;
  const { draft, badges, tone } = stored(entry, linked && !v.active);
  const f = entry.freshness;
  if (inertReason(entry)) badges.push(t("badge.inert"));
  if (d.read_only) badges.push(t("badge.readOnly"));
  if (f?.stale) badges.push(t("badge.stale"));
  if (f?.last_error) badges.push(t("badge.refreshError"));
  if (f?.held) badges.push(t("badge.held"));
  if (f?.domain_moved.length) badges.push(t("badge.domainMoved"));
  // The stripe is the colour of the exit that carries the traffic.
  const color = d.exits.length > 0 ? routingColor(m, v) : null;
  return {
    key,
    title: d.name,
    subtitle: destinationSubtitle(d, entry),
    draft,
    tone: f?.stale || f?.last_error ? "warn" : tone,
    badges,
    alerts: [
      ...(entry.hand_edit ? [t("badge.handEdit")] : []),
      ...(m.overlaps.some((o) => o.a === d.id || o.b === d.id) ? [t("badge.overlap")] : []),
    ],
    color,
  };
}

const KIND: Record<Exclude<ExitKind, { Other: string }>, string> = {
  Wan: "WAN",
  WireGuard: "WireGuard",
  OpenVpn: "OpenVPN",
};
/** The exit's kind as the router names it. */
export const kindName = (k: ExitKind): string => (typeof k === "string" ? KIND[k] : k.Other);
/** The exit's connection state in words. */
export const exitStatus = (status: Exit["status"]): string => t(`exit.status.${status}`);

function exitCard(m: Model, e: Exit): CardView {
  const kind = kindName(e.kind);
  const state = e.kind === "Wan" ? t("exit.direct") : e.enabled ? exitStatus(e.status) : t("exit.off");
  return {
    key: exitKey(e.id),
    title: exitTitle(e),
    subtitle: `${kind} · ${state}`,
    detail: e.ip_info ? [flag(e.ip_info.country_iso), e.ip_info.ip].filter(Boolean).join(" ") : undefined,
    draft: false,
    tone: e.enabled ? "normal" : "muted",
    badges: [],
    color: exitColor(m, e.id),
  };
}

export function columns(m: Model): { who: CardView[]; where: CardView[]; via: CardView[] } {
  const all = routingViews(m);
  const views = new Map(all.map((v) => [v.d.id, v]));
  return {
    who: m.groups.flatMap((s) => {
      const g = current(s);
      return g ? [groupCard(s, g, all, groupSubtitle(g.members, m.networks))] : [];
    }),
    where: m.destinations.flatMap((s) => {
      const d = current(s);
      return d ? [destinationCard(m, s, d, views.get(d.id)!)] : [];
    }),
    via: m.exits.map((e) => exitCard(m, e)),
  };
}

/**
 * Each destination written out on its cards, for narrow screens where arrows
 * are hidden: on a group or exit card the destination and its other side, on
 * the destination card its groups and exits.
 */
export function connections(m: Model): Record<string, { id: number; text: string }[]> {
  const name = cardNames(m);
  const list = (keys: string[]) => (keys.length ? keys.map(name).join(", ") : "—");
  const out: Record<string, { id: number; text: string }[]> = {};
  for (const v of routingViews(m)) {
    const { id, groups, exits } = v.d;
    if (!groups.length && !exits.length) continue;
    const [gs, es, here] = [groups.map(groupKey), exits.map(exitKey), destinationKey(id)];
    const off = offMark(v);
    for (const g of gs) (out[g] ??= []).push({ id, text: `${name(here)} → ${list(es)}${off}` });
    (out[here] ??= []).push({ id, text: `${list(gs)} → ${list(es)}${off}` });
    for (const e of es) (out[e] ??= []).push({ id, text: `${list(gs)} → ${name(here)}${off}` });
  }
  return out;
}

/**
 * Destinations the router sends through an exit, from their applied state:
 * what switching the exit changes. Never-applied drafts are left out; `draft`
 * marks a destination with unapplied changes.
 */
export function destinationsOnExit(
  m: Model,
  exitId: string,
): { id: number; title: string; killSwitch: boolean; enabled: boolean; draft: boolean }[] {
  return m.destinations.flatMap((entry) => {
    const d = entry.applied;
    if (!d || !d.exits.includes(exitId)) return [];
    return [{ id: d.id, title: d.name, killSwitch: d.kill_switch, enabled: d.enabled, draft: entry.draft !== null }];
  });
}

/** What switching an exit means for one of `destinationsOnExit`, in words. */
export function exitConsequence(c: { killSwitch: boolean; enabled: boolean; draft: boolean }, enabling: boolean): string {
  const note = c.draft ? t("exit.unapplied") : "";
  if (!c.enabled) return t("exit.destinationOff") + note;
  if (enabling) return t("exit.backThrough") + note;
  return (c.killSwitch ? t("exit.blocked") : t("exit.defaultRoute")) + note;
}

/** "in 1 destination", "in 3 destinations". */
export function inDestinations(n: number): string {
  return t("common.inDestinations", { n, word: plural(n, words.destination) });
}

/** The destinations linked to group or exit `id` on the map, drafts included. */
export function destinationsOf(m: Model, side: "group" | "exit", id: number | string): { id: number; title: string }[] {
  const titles = destinationTitles(m);
  return m.destinations.flatMap((s) => {
    const d = current(s);
    const linked = side === "group" ? d?.groups.includes(id as number) : d?.exits.includes(id as string);
    return d && linked ? [{ id: d.id, title: destinationName(d.id, titles) }] : [];
  });
}
