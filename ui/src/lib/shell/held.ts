/** Context key: the app gives drawer contents a way to say they are held. */
export const HELD = Symbol("drawer-held");
export type HeldReport = (held: boolean) => void;

/** Context key: the drawer host gives a settings form a place for its footer; without one (outside a drawer) the form draws it itself. */
export const FOOTER = Symbol("drawer-footer");
export type FooterHost = (bar: import("svelte").Snippet | null) => void;
