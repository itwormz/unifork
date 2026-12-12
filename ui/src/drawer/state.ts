// What the right drawer shows (S3). One at a time.
import type { Connection } from "../lib/model/links";

export type Tab = "overview" | "settings" | "journal";
export type DrawerState =
  | { kind: "object"; key: string; tab: Tab; link?: Connection }
  | { kind: "new"; what: "group" | "destination" }
  | { kind: "vpn" }
  | { kind: "queue" };

/** Which drawer this is: the same identity keeps its content mounted. */
export const identity = (s: DrawerState): string =>
  s.kind === "object" ? `object:${s.key}` : s.kind === "new" ? `new:${s.what}` : s.kind;
