// Where a group or an exit is used: the keys of the destinations that link to it.
import { current, destinationKey, destinationsOnExit } from "./model";
import type { Model } from "../server/types";

/**
 * The destinations (`destination:3`) that use group `group:2` or exit `exit:wg0`, in model order.
 * An exit counts the drafts' links and what the router has now: both are what removing it touches.
 * Other keys, and objects nobody uses, give an empty list.
 */
export function usedBy(model: Model, key: string): string[] {
  const [kind, id] = key.split(/:(.*)/);
  const onRouter = new Set(kind === "exit" ? destinationsOnExit(model, id).map((d) => d.id) : []);
  return model.destinations.flatMap((entry) => {
    const d = current(entry);
    const here = d ?? entry.applied;
    if (!here) return [];
    const linked = kind === "group" ? d?.groups.includes(Number(id)) : kind === "exit" && (d?.exits.includes(id) || onRouter.has(here.id));
    return linked ? [destinationKey(here.id)] : [];
  });
}
