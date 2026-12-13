import type { HandEdit, Model } from "../../src/lib/server/types";
import { model } from "./model";

/** 4 tracked addresses; the router holds 5: one added by hand. */
export const EDIT: HandEdit = {
  router_count: 5,
  tracked_count: 4,
  tracked_at: 1_800_000_000,
  added: ["203.0.113.9/32"],
  added_count: 1,
  removed: [],
  removed_count: 0,
  revision: "rev-1",
};

/** «Видео» (3) tracks its addresses by domains, and they were edited on the router. */
export function handEdited(m: Model = model(), edit: HandEdit = EDIT): Model {
  const entry = m.destinations.find((s) => s.applied?.id === 3)!;
  entry.applied!.kind = "Domains";
  entry.applied!.domains = ["video.example.com"];
  entry.hand_edit = edit;
  return m;
}
