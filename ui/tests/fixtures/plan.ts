import type { PlanItemView } from "../../src/lib/server/types";

/** A plan item with the given fields; the rest as for a plain rule create. */
export function item(over: Partial<PlanItemView> & { id: string }): PlanItemView {
  return {
    action: "create",
    title: over.id,
    writes_router: true,
    destinations: [],
    blocked: null,
    needs_confirmation: false,
    addresses: null,
    kill_switch: null,
    rule_name: null,
    recreate: false,
    ...over,
  };
}
