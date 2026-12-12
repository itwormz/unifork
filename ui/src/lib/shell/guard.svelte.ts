// Unsaved edits (S2): whatever holds some marks `dirty`; every way out asks first.

export const guard = $state({ dirty: false });

let asker: (() => Promise<boolean>) | null = null;
let pending: Promise<boolean> | null = null;

/** The app's dialog "Discard changes?", resolved with the answer. */
export function setAsker(ask: () => Promise<boolean>): void {
  asker = ask;
}

let held = false;
let released: (() => void)[] = [];

/** The app reports whether a request runs or a Confirm is up: no question is put to the user meanwhile. */
export function setHeld(on: boolean): void {
  held = on;
  if (on) return;
  const waiting = released;
  released = [];
  for (const go of waiting) go();
}

/**
 * `true` when nothing is unsaved or the user agrees to lose it (then `dirty` is cleared).
 * One question at a time: while it is open, every caller gets the same answer.
 * While the drawer is held for its request, the question waits for the request to end:
 * the answer "yes" must not drop the mark of a form whose save may still fail.
 */
export function canLeave(): Promise<boolean> {
  if (!guard.dirty) return Promise.resolve(true);
  if (held) {
    pending ??= new Promise<void>((resolve) => released.push(resolve))
      .then(() => {
        pending = null;
        return canLeave();
      });
    return pending;
  }
  const ask = asker;
  if (!ask) return Promise.resolve(false);
  pending ??= ask()
    .then((yes) => {
      if (yes) guard.dirty = false;
      return yes;
    })
    .finally(() => (pending = null));
  return pending;
}

/** Marks the app dirty while `isDirty()` holds; the mark goes when the caller is destroyed. Call during component setup. */
export function trackDirty(isDirty: () => boolean): void {
  $effect(() => {
    guard.dirty = isDirty();
    return () => {
      guard.dirty = false;
    };
  });
}
