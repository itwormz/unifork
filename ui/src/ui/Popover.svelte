<script lang="ts">
  // A panel that hangs from a button or a field: a list of choices, a small menu. It opens in the
  // browser's top layer, above the drawer and any z-index, and stays inside the window.
  // It is open while it is on the page: the owner shows it with {#if} and handles Escape and focus.
  // Its content scrolls when the panel is short of room: give the scrolling child `min-height: 0`.
  import { onMount, type Snippet } from "svelte";

  interface Props {
    /** What it hangs from. */
    anchor: HTMLElement;
    /** "fill": the anchor's width, from its left edge; "end": its own width, right edges together. */
    align: "fill" | "end";
    children: Snippet;
  }
  let { anchor, align, children }: Props = $props();

  let panel: HTMLDivElement;
  const GAP = 4;
  const EDGE = 8;
  /** Above the anchor: chosen when it opens, kept while it fits, so typing does not make it jump. */
  let up: boolean | undefined;
  /** Where the anchor was when the panel was last placed. */
  let placedAt: DOMRect | undefined;

  /** On the side of the anchor with room for it, or with more room; never past the edges of what is visible. */
  function place(e?: Event) {
    // Scrolling its own list moves nothing.
    if (e?.target instanceof Node && panel.contains(e.target)) return;
    const a = anchor.getBoundingClientRect();
    placedAt = a;
    // The visible part of the window: an on-screen keyboard takes the bottom of it.
    const view = window.visualViewport;
    const viewTop = view?.offsetTop ?? 0;
    const viewBottom = viewTop + (view?.height ?? innerHeight);
    // An anchor scrolled out of sight leaves nothing to hang from.
    panel.style.visibility = a.bottom < viewTop || a.top > viewBottom ? "hidden" : "";

    if (align === "fill") panel.style.width = `${a.width}px`;
    const width = panel.offsetWidth;
    const room = document.documentElement.clientWidth;
    const left = align === "fill" ? a.left : a.right - width;
    panel.style.left = `${Math.max(EDGE, Math.min(left, room - width - EDGE))}px`;

    panel.style.maxHeight = "";
    const height = panel.offsetHeight;
    const below = viewBottom - EDGE - (a.bottom + GAP);
    const above = a.top - GAP - (viewTop + EDGE);
    const fits = (side: boolean) => height <= (side ? above : below);
    if (up === undefined || (!fits(up) && (up ? below : above) > (up ? above : below))) up = height > below && above > below;
    panel.style.maxHeight = `${Math.max(0, up ? above : below)}px`;
    // Held by the edge next to the anchor, so a list that shrinks as one types stays at the field.
    panel.style.top = up ? "auto" : `${a.bottom + GAP}px`;
    panel.style.bottom = up ? `${innerHeight - a.top + GAP}px` : "auto";
  }

  onMount(() => {
    panel.showPopover();
    place();
    // Scrolling anything under it, the drawer or the page, moves the anchor; so do the keyboard
    // and changes of either size.
    const resized = new ResizeObserver(() => place());
    resized.observe(panel);
    resized.observe(anchor);
    document.addEventListener("scroll", place, { capture: true, passive: true });
    window.visualViewport?.addEventListener("resize", place);
    window.visualViewport?.addEventListener("scroll", place);
    // The page can also move the anchor with no scroll and no size change, a message appearing above a field:
    // while the panel is open, it checks every frame where the anchor is.
    let frame = requestAnimationFrame(function follow() {
      frame = requestAnimationFrame(follow);
      const now = anchor.getBoundingClientRect();
      if (now.top !== placedAt?.top || now.left !== placedAt?.left) place();
    });
    return () => {
      cancelAnimationFrame(frame);
      resized.disconnect();
      document.removeEventListener("scroll", place, { capture: true });
      window.visualViewport?.removeEventListener("resize", place);
      window.visualViewport?.removeEventListener("scroll", place);
    };
  });
</script>

<svelte:window onresize={() => place()} />

<div class="popover" popover="manual" bind:this={panel}>
  {@render children()}
</div>

<style>
  .popover {
    inset: auto;
    max-width: calc(100vw - 16px);
    margin: 0;
    padding: 0;
    flex-direction: column;
    overflow: hidden;
    border: 1px solid var(--line);
    border-radius: var(--radius-surface);
    background: var(--card);
    color: var(--text);
    box-shadow: var(--shadow-menu);
  }
  .popover:popover-open {
    display: flex;
  }
</style>
