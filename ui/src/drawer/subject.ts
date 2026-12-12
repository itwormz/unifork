// The object a drawer shows, found by its card key: the model as it is now.
import type { Destination, DestinationEntry, Exit, Group, Model, Stored } from "../lib/server/types";
import { t } from "../lib/i18n";
import type { Connection } from "../lib/model/links";
import { current, exitTitle, kindName } from "../lib/model/model";

export type Subject =
  | { kind: "destination"; entry: DestinationEntry; d: Destination }
  | { kind: "group"; entry: Stored<Group>; g: Group }
  | { kind: "exit"; exit: Exit };

/** A destination of the model by id, with its value on the map (the draft over the applied one). */
export function destinationEntry(model: Model, id: number) {
  const entry = model.destinations.find((s) => current(s)?.id === id);
  const d = entry && current(entry);
  return entry && d ? { entry, d } : null;
}

/** The object behind `key` (`destination:3`, `group:2`, `exit:wg0`); `null` once it is gone from the model. */
export function subjectOf(model: Model, key: string): Subject | null {
  const [kind, id] = key.split(/:(.*)/);
  if (kind === "destination") {
    const found = destinationEntry(model, Number(id));
    return found ? { kind: "destination", ...found } : null;
  }
  if (kind === "group") {
    const entry = model.groups.find((s) => current(s)?.id === Number(id));
    const g = entry && current(entry);
    return entry && g ? { kind: "group", entry, g } : null;
  }
  const exit = model.exits.find((e) => e.id === id);
  return kind === "exit" && exit ? { kind: "exit", exit } : null;
}

/** Whether the destination still has the link: a group in its groups, an exit in its exits. */
export function hasLink(model: Model, link: Connection): boolean {
  const d = destinationEntry(model, link.destination)?.d;
  if (!d) return false;
  return link.group !== undefined ? d.groups.includes(link.group) : link.exit !== undefined && d.exits.includes(link.exit);
}

export function titleOf(s: Subject): string {
  return s.kind === "destination" ? s.d.name : s.kind === "group" ? s.g.name : exitTitle(s.exit);
}

/** "Destination · domains · draft": what the object is, its kind and whether it waits for "Apply". */
export function subtitleOf(s: Subject): string {
  if (s.kind === "exit") return [t("exit.title"), kindName(s.exit.kind)].join(" · ");
  const draft = s.entry.draft !== null ? [t("drawer.draft")] : [];
  if (s.kind === "group") return [t("group.title"), ...draft].join(" · ");
  return [t("dest.title"), t(`dest.kind.${s.d.kind}`), ...draft].join(" · ");
}
