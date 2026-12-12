import { getContext } from "svelte";
import { HELD, type HeldReport } from "./held";

/**
 * Tells the app, while `isHeld()` holds, that a request runs or a Confirm is up:
 * the drawer stays as it is and no other object replaces it. Call during component setup.
 */
export function reportHeld(isHeld: () => boolean): void {
  const report = getContext<HeldReport | undefined>(HELD);
  $effect(() => {
    if (!isHeld()) return;
    report?.(true);
    return () => report?.(false);
  });
}
