// Screens by `location.hash` (S1): `#/map`, `#/journal`, `#/settings/<section>`.

import { canLeave, guard } from "./guard.svelte";

export type Screen = "map" | "journal" | "settings";
export type Section = "router" | "dns" | "refresh" | "notifications" | "profile" | "data" | "about";

const SCREENS: Screen[] = ["map", "journal", "settings"];
export const SECTIONS: Section[] = ["router", "dns", "refresh", "notifications", "profile", "data", "about"];

/** Where the app is now; reactive. */
export const route = $state<{ screen: Screen; section: Section }>({ screen: "map", section: "router" });

/** An empty or unknown address is the map; an unknown section is the first one. */
export function parseHash(hash: string): { screen: Screen; section: Section } {
  const [screen, section] = hash.replace(/^#\/?/, "").split("/");
  const known = SCREENS.find((s) => s === screen);
  if (!known) return { screen: "map", section: "router" };
  return { screen: known, section: SECTIONS.find((s) => s === section) ?? "router" };
}

/** Each history entry carries its place in `history.state`, so a Back or Forward knows how far it went. */
const stamp = (idx: number) => history.replaceState({ idx }, "");
const indexOf = (): number | null => {
  const idx = (history.state as { idx?: unknown } | null)?.idx;
  return typeof idx === "number" ? idx : null;
};

/** Follows the address bar; stops when the returned function is called. */
export function startRouting(): () => void {
  let accepted = location.hash;
  let acceptedIdx = indexOf() ?? 0;
  /** Where the history cursor is. */
  let seen = acceptedIdx;
  /** Our own `history.go` that puts the cursor back: it is not a new move. */
  let restoring = false;
  let asking = false;
  stamp(acceptedIdx);
  Object.assign(route, parseHash(accepted));

  const accept = (hash: string, idx: number) => {
    accepted = hash;
    acceptedIdx = idx;
    Object.assign(route, parseHash(hash));
  };

  const onchange = async () => {
    const stamped = indexOf();
    // A new entry (link, `location.hash = …`) has no stamp yet.
    const push = stamped === null;
    const idx = stamped ?? seen + 1;
    const next = location.hash;
    if (push) stamp(idx);
    seen = idx;
    if (restoring && idx === acceptedIdx) {
      restoring = false;
      return;
    }
    if (next === accepted) {
      acceptedIdx = idx;
      return;
    }
    if (!guard.dirty) return accept(next, idx);
    const back = location.pathname + location.search + accepted;
    // One question is open: a further push is put back at once, a further traversal waits for the answer.
    if (asking) return push ? history.replaceState({ idx }, "", back) : undefined;
    asking = true;
    // A pushed entry is rewritten to the old address; "yes" pushes again. A Back or Forward
    // is left where the browser put it until the answer: "no" walks the cursor back.
    if (push) history.replaceState({ idx }, "", back);
    const yes = await canLeave();
    asking = false;
    if (push) {
      if (yes) location.hash = next;
    } else if (yes) accept(location.hash, seen);
    else if (seen !== acceptedIdx) {
      restoring = true;
      history.go(acceptedIdx - seen);
    }
  };
  window.addEventListener("hashchange", onchange);
  return () => window.removeEventListener("hashchange", onchange);
}
