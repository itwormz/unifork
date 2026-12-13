import { isKey, plural, t, words, type Key } from "../i18n";
import { SETTINGS_ITEM, current, destinationName } from "./model";
import type { ApplyItemView, CodeView, Model, PlanAction, PlanItemView, Stored } from "../server/types";

export type QueueSummary = {
  /** Items that write a rule: free ones and confirmed deletes. */
  router: PlanItemView[];
  /** Items that only change UniFork. */
  local: PlanItemView[];
  /** Items that will not run, with the reason in `blocked`. */
  blocked: PlanItemView[];
  /** Deletes of applied rules not confirmed yet; they run only once confirmed. */
  needConfirm: PlanItemView[];
  /** Entries the router items send. */
  records: number;
  /** Destinations whose new rule blocks traffic when the exit is down. */
  killSwitch: number;
};

/** A delete waiting for confirmation is blocked by the core but not stuck. */
const stuck = (i: PlanItemView) => i.blocked !== null && !i.needs_confirmation;

/** What an apply would do with `confirmed` checked. */
export function summarize(items: PlanItemView[], confirmed: ReadonlySet<string> = new Set()): QueueSummary {
  const open = items.filter((i) => !stuck(i));
  const waiting = (i: PlanItemView) => i.needs_confirmation && !confirmed.has(i.id);
  const router = open.filter((i) => i.writes_router && !waiting(i));
  const killSwitch = new Set(
    router.filter((i) => i.kill_switch === true && i.action !== "delete").flatMap((i) => i.destinations),
  );
  return {
    router,
    local: open.filter((i) => !i.writes_router && !waiting(i)),
    blocked: items.filter(stuck),
    needConfirm: items.filter(waiting),
    records: router.reduce((sum, i) => sum + (i.addresses ?? 0), 0),
    killSwitch: killSwitch.size,
  };
}

/** The summary above the item list; empty parts are left out. */
export function summaryLines(s: QueueSummary): string[] {
  const lines: string[] = [];
  if (s.router.length) {
    lines.push(
      t("queue.toRouter", {
        rules: s.router.length,
        rulesWord: plural(s.router.length, words.rule),
        records: s.records,
        recordsWord: plural(s.records, words.record),
      }),
    );
  }
  if (s.killSwitch) {
    lines.push(t("queue.killSwitch", { n: s.killSwitch, word: plural(s.killSwitch, words.destination) }));
  }
  if (s.local.length) lines.push(t("queue.localOnly", { n: s.local.length }));
  if (s.needConfirm.length) lines.push(t("queue.needConfirm", { n: s.needConfirm.length }));
  if (s.blocked.length) lines.push(t("queue.blocked", { n: s.blocked.length }));
  return lines;
}

export const actionText = (action: PlanAction): string => t(`queue.action.${action}`);

export const resultText = (result: ApplyItemView["result"]): string => t(`queue.result.${result}`);

/** The item runs on apply: free, or a delete the user confirmed. */
const runnable = (i: PlanItemView, confirmed: ReadonlySet<string>) =>
  i.blocked === null || (i.needs_confirmation && confirmed.has(i.id));

export const canApply = (items: PlanItemView[], confirmed: ReadonlySet<string>): boolean =>
  items.some((i) => runnable(i, confirmed));

/** What goes into `confirmed`: checked ids of items that ask for it. */
export const confirmedIds = (items: PlanItemView[], checked: ReadonlySet<string>): string[] =>
  items.filter((i) => i.needs_confirmation && checked.has(i.id)).map((i) => i.id);

/** The router driver reports in English; the core's own reasons come as they are. */
const ROUTER_REASONS: [string, Key][] = [
  ["router unavailable", "reason.unavailable"],
  ["router rejected the change", "reason.rejected"],
  ["rule was changed on the router meanwhile", "reason.changed"],
  ["change not confirmed by read-back", "reason.unconfirmed"],
  ["unsupported by this router", "reason.unsupported"],
];

/**
 * A reason in the current language: UniFork's own by its codes, the router's
 * by its English words; any other text as the server sent it.
 */
export function reasonText(reason: string | null, codes: CodeView[] = []): string {
  if (reason === null) return "";
  const keys = codes.map((c) => `code.${c.code}`);
  if (codes.length && keys.every(isKey)) return codes.map((c, i) => t(keys[i] as Key, c.params)).join("; ");
  for (const [raw, key] of ROUTER_REASONS) {
    if (reason === raw || reason.startsWith(`${raw}:`)) return t(key) + reason.slice(raw.length);
  }
  return reason;
}

/** The discard refusal, with destination names instead of ids. */
export const divergedText = (destinations: number[], titles: Record<number, string>): string =>
  t("api.diverged", { list: destinations.map((d) => destinationName(d, titles)).join("; ") });

/**
 * A result's subject for an item the shown plan did not have, from its id
 * (`group:2`, `destination:3`); the bare id when nothing matches.
 */
export function resultTitle(id: string, m: Model): string {
  if (id === SETTINGS_ITEM) return t("transfer.localSettings");
  const [kind, raw] = id.split(":");
  const n = Number(raw);
  if (kind === "group") {
    const g = m.groups.map(current).find((x) => x?.id === n);
    if (g) return t("queue.groupTitle", { name: g.name });
  }
  if (kind === "destination") {
    const d = m.destinations.map(current).find((x) => x?.id === n);
    if (d) return t("queue.destinationTitle", { name: d.name });
  }
  return id;
}

/** The entity with the current id `n`, and whether it is marked for deletion. */
function find<T extends { id: number }>(all: Stored<T>[], n: number): { value: T; deleted: boolean } | null {
  for (const s of all) {
    const value = current(s);
    if (value?.id === n) return { value, deleted: s.draft === "Delete" };
  }
  return null;
}

/**
 * The object a plan item belongs to, from its id (`group:2`, `destination:3`);
 * `null` for an item that names neither.
 */
export function objectId(id: string): { kind: "group" | "destination"; id: number } | null {
  const [kind, raw] = id.split(":");
  const n = Number(raw);
  if ((kind === "group" || kind === "destination") && Number.isInteger(n)) return { kind, id: n };
  return null;
}

/**
 * A plan item's title in the current language, from its id and the model: a
 * rule item is titled by its destination, a rule delete by the rule's name.
 * The server's title when neither names it.
 */
export function planTitle(item: PlanItemView, m: Model): string {
  if (item.id === SETTINGS_ITEM) return t("transfer.localSettings");
  const [kind, raw] = item.id.split(":");
  const n = Number(raw);
  if (item.action === "delete") return item.rule_name ? t("queue.ruleTitle", { name: item.rule_name }) : item.title;
  if (kind === "group") {
    const g = find(m.groups, n);
    if (g) return t(g.deleted ? "queue.groupDeleteTitle" : "queue.groupTitle", { name: g.value.name });
  }
  if (kind === "destination") {
    const d = find(m.destinations, n);
    if (d) return t(d.deleted ? "queue.destinationDeleteTitle" : "queue.destinationTitle", { name: d.value.name });
  }
  return item.title;
}
