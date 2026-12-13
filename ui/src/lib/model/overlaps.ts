// Overlaps in words: two destinations that catch the same traffic for
// different exits, as the overview and the changes panel tell them.

import { t, type Key } from "../i18n";
import type { Destination, Model, Overlap, OverlapWho } from "../server/types";
import { carrier, current, exitTitle } from "./model";

/** How many shared people or targets a line names before "and N more". */
const NAMED = 3;

/** The overlaps a destination is part of. */
export const overlapsOf = (m: Model, id: number): Overlap[] => m.overlaps.filter((o) => o.a === id || o.b === id);

/** The other destination of an overlap, from `id`'s side. */
export const otherOf = (o: Overlap, id: number): number => (o.a === id ? o.b : o.a);

function destination(m: Model, id: number): Destination | null {
  const entry = m.destinations.find((e) => current(e)?.id === id);
  return entry ? current(entry) : null;
}

export const destinationTitle = (m: Model, id: number): string => destination(m, id)?.name ?? t("common.number", { id });

/** The exit a destination's traffic takes, of the exits it lists (the draft over the applied ones). */
function exitName(m: Model, id: number): string {
  const entry = m.destinations.find((e) => current(e)?.id === id);
  const exitId = entry ? carrier(m, entry) : null;
  const exit = m.exits.find((e) => e.id === exitId);
  return exit ? exitTitle(exit) : (exitId ?? "—");
}

function networkName(m: Model, id: string): string {
  return m.networks.find((n) => n.id === id)?.name ?? id;
}

function clientName(m: Model, mac: string): string {
  return m.clients.find((c) => c.mac === mac)?.name ?? mac;
}

/** One of `who` by name: a device, «network X», «all devices». */
function whoName(m: Model, w: OverlapWho, genitive = false): string {
  if (w === "all") return t(genitive ? "overlap.ofAll" : "overlap.allDevices");
  if ("network" in w) return t(genitive ? "overlap.ofNetwork" : "overlap.network", { name: networkName(m, w.network) });
  return clientName(m, w.device);
}

/** How destination `id` catches `w`: as a device, through a network, through all devices. */
function how(m: Model, id: number, w: OverlapWho): string {
  if (w === "all") return t("overlap.viaAll");
  const groups = (destination(m, id)?.groups ?? []).flatMap((g) => {
    const stored = m.groups.find((s) => current(s)?.id === g);
    const group = stored ? current(stored) : null;
    return group ? [group.members] : [];
  });
  // The rule is written for all devices then: the named ones are not told apart.
  if (groups.includes("All")) return t("overlap.viaAll");
  const members = groups.flatMap((g) => (g === "All" ? [] : [g.Some]));
  if ("network" in w) return members.some((s) => s.networks.includes(w.network)) ? t("overlap.asNetwork") : t("overlap.viaAll");
  if (members.some((s) => s.devices.includes(w.device))) return t("overlap.asDevice");
  const network = m.clients.find((c) => c.mac === w.device)?.network;
  if (network && members.some((s) => s.networks.includes(network))) {
    return t("overlap.viaNetwork", { name: networkName(m, network) });
  }
  return t("overlap.viaAll");
}

/** Some names and "and N more". */
function named(names: string[]): string {
  const shown = names.slice(0, NAMED).join(", ");
  return names.length > NAMED ? `${shown} ${t("overlap.more", { n: names.length - NAMED })}` : shown;
}

/** Who both catch, and for one person how each side catches them. */
export function whoLine(m: Model, o: Overlap, id: number): string {
  if (o.who.length !== 1) return named(o.who.map((w) => whoName(m, w)));
  const [w] = o.who;
  const [here, there] = [how(m, id, w), how(m, otherOf(o, id), w)];
  const who = whoName(m, w);
  return here === there ? t("overlap.whoBoth", { who }) : t("overlap.whoHereThere", { who, here, there });
}

/** The traffic both catch. */
export function whatLine(o: Overlap): string {
  return o.everything ? t("overlap.everything") : named([...o.domains, ...o.addresses]);
}

/** Where the shared traffic likely goes, and why; or that the router decides, and why. */
export function goesLine(m: Model, o: Overlap): string {
  if (o.winner === null || o.why === null) {
    return `${t("overlap.unknown")}: ${t(o.why === "split" ? "overlap.unknownSplit" : "overlap.unknownWhy")}`;
  }
  const winner = t("overlap.winner", { name: destinationTitle(m, o.winner), exit: exitName(m, o.winner) });
  return `${winner}: ${t(`overlap.why.${o.why}` as Key)}`;
}

/** The changes panel's line for an item of destination `id`. */
export function planLine(m: Model, o: Overlap, id: number): string {
  const values = {
    name: destinationTitle(m, otherOf(o, id)),
    who: named(o.who.map((w) => whoName(m, w, true))),
    what: whatLine(o),
    exit: o.winner === null ? "" : exitName(m, o.winner),
  };
  if (o.winner === null) return t("overlap.plan.unknown", values);
  return t(o.winner === id ? "overlap.plan.here" : "overlap.plan.there", values);
}
