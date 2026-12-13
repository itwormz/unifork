// Hand edits of tracked addresses on the router: what the top bar counts and
// how the notice words the difference.

import { t } from "../i18n";
import type { HandEdit, Model } from "../server/types";
import { current } from "./model";

/** How many addresses a line names before «and N more». */
const NAMED = 3;

/** The destinations waiting for a choice about a hand edit, by card key. */
export function handEdits(m: Model): { key: string; title: string }[] {
  return m.destinations.flatMap((entry) => {
    const d = current(entry);
    return entry.hand_edit && d ? [{ key: `destination:${d.id}`, title: d.name }] : [];
  });
}

/** An address as people write it: a single host without its prefix length; a network keeps it. */
export const shown = (value: string): string => {
  const host = value.includes(":") ? "/128" : "/32";
  return value.endsWith(host) ? value.slice(0, -host.length) : value;
};

/** Up to `NAMED` addresses, then «and N more» for the rest of `count`. */
export function named(values: string[], count: number): string {
  const list = values.slice(0, NAMED).map(shown).join(", ");
  const rest = count - Math.min(values.length, NAMED);
  return rest > 0 ? `${list} ${t("overlap.more", { n: rest })}` : list;
}

/** «5 IP — added: …; removed: …» for the router's list. */
export function routerLine(edit: HandEdit): string {
  const parts = [
    edit.added_count > 0 ? t("handEdit.added", { list: named(edit.added, edit.added_count) }) : null,
    edit.removed_count > 0 ? t("handEdit.removed", { list: named(edit.removed, edit.removed_count) }) : null,
  ].filter((p) => p !== null);
  const count = t("handEdit.count", { n: edit.router_count });
  return parts.length ? `${count} — ${parts.join("; ")}` : count;
}
