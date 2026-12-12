// Saving a destination's routing body: the map's drags and the drawer's Overview
// buttons build the new body from the model (`withLink` & co.) and go through
// here, so the lock, the error text and the model re-read behave the same way.

import { errorText, type saveRouting } from "../server/api";
import { current } from "./model";
import { routingLock } from "./savelock.svelte";
import type { DestinationEntry, RoutingBody } from "../server/types";

export interface RoutingDeps {
  api: { saveRouting: typeof saveRouting };
  /** The model changed on the server: read it again. */
  changed: () => Promise<boolean> | void;
}

/** `saved`: the body went in and the model was asked for. `error`: the server's refusal, worded. */
export type RoutingSave = { saved: boolean; error?: string };

/**
 * One save at a time, shared between the map and the drawer; the lock is held
 * until the model is read again. Refused while a save runs or the model is
 * stale: then nothing is sent and `saved` is `false` without an error.
 */
export async function saveRoutingEdit(entry: DestinationEntry, edit: (b: RoutingBody) => RoutingBody | null, deps: RoutingDeps): Promise<RoutingSave> {
  if (routingLock.busy || routingLock.stale) return { saved: false };
  const d = current(entry);
  const id = d?.id;
  const body = d && edit(d);
  if (id === undefined || !body) return { saved: false };
  routingLock.busy = true;
  try {
    await deps.api.saveRouting(id, body);
    // The save went through; if the model could not be read again, the next edit would build on the old one.
    if ((await deps.changed()) === false) routingLock.stale = true;
    return { saved: true };
  } catch (e) {
    return { saved: false, error: errorText(e) };
  } finally {
    routingLock.busy = false;
  }
}
