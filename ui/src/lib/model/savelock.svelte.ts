import { t } from "../i18n";

// One routing save at a time across the map and the drawer: both build
// the whole body from the model, and a save replaces it, so a second one in
// flight would silently undo the first. Held until the model is read again.
//
// `stale`: a save went through but the model could not be read again, so the
// next edit would be built from the old model and undo it. Edits are refused
// until a fresh model arrives.

export const routingLock = $state({ busy: false, stale: false });

/** Why link edits are refused now (a tooltip for a disabled control); `undefined` when they are not. */
export const lockReason = (): string | undefined =>
  routingLock.busy ? t("map.refuse.busy") : routingLock.stale ? t("map.refuse.stale") : undefined;
