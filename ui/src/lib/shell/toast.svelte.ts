// Short messages at the bottom of the screen (spec §9): shown for 3 s, never
// shifting the layout.

export const TOAST_MS = 3000;

export const toasts: { id: number; text: string }[] = $state([]);

/** Layers over the page open now, the top one last: modal dialogs and the narrow drawer. The page under them is inert, so toasts show inside the top one. */
export const dialogs: symbol[] = $state([]);

let next = 0;

/** Shows `text` for three seconds by default. */
export function toast(text: string, duration = TOAST_MS): () => void {
  const id = next++;
  toasts.push({ id, text });
  function dismiss() {
    clearTimeout(timer);
    const at = toasts.findIndex((x) => x.id === id);
    if (at >= 0) toasts.splice(at, 1);
  }
  const timer = setTimeout(dismiss, duration);
  return dismiss;
}
