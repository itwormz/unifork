<script lang="ts">
  import * as realApi from "../lib/server/api";
  import { CardDrag } from "../lib/board/carddrag.svelte";
  import { narrow, type Point } from "../lib/board/drag";
  import type { Column } from "../lib/model/model";
  import { rectWithin, type Rect } from "../lib/board/edges";
  import { t } from "../lib/i18n";
  import { LinkDrag } from "../lib/board/linkdrag.svelte";
  import { links, linkKey, litBy, type Connection, type Selection } from "../lib/model/links";
  import { columns, connections, destinationKey, destinationTitles } from "../lib/model/model";
  import type { Model } from "../lib/server/types";
  import Card from "./Card.svelte";
  import ColumnView from "./Column.svelte";
  import Edges from "./Edges.svelte";

  interface Props {
    model: Model;
    noodles?: (eaten: number, total: number, finished: boolean) => void;
    /** What is selected; `App` keeps it. */
    selected: Selection | null;
    /** A card was clicked, or the empty board (`null`) or Escape cleared the selection. */
    onselect: (s: Selection | null) => void;
    /** A card was double clicked: open its editor or panel. */
    onopen: (key: string) => void;
    /** The «+» card ending a column: a new group, destination or VPN. */
    onadd?: (kind: "group" | "destination" | "vpn") => void;
    api?: Pick<typeof realApi, "saveRouting">;
    /** A link was saved: re-read the model; `false` when the re-read failed. */
    onchanged?: () => Promise<boolean> | void;
    /** The key of the destination whose open drawer holds unsaved edits: its links are not edited here (S6). */
    editing?: string | null;
  }
  let { model, noodles, selected, onselect, onopen, onadd, api = realApi, onchanged, editing = null }: Props = $props();

  const cols = $derived(columns(model));
  // A link whose removal is being saved is hidden at once; it comes back if the save fails.
  const arrows = $derived(links(model).filter((l) => !linking.removing.has(linkKey(l.conn))));
  const routes = $derived(connections(model));
  const titles = $derived(destinationTitles(model));
  const names = $derived(Object.fromEntries([...cols.who, ...cols.where, ...cols.via].map((c) => [c.key, c.title])));

  // A port dragged towards the next column, a grabbed end of a link, the hint line, one save at a time.
  const linking = new LinkDrag({ model: () => model, rects: () => rects, point: (e) => point(e), api: () => api, changed: () => onchanged?.(), panelDirty: (id) => editing === destinationKey(id) });
  $effect(() => () => linking.destroy());
  const drag = $derived(linking.drag);

  // V1: the order of this browser; while a card is dragged by its body its column shows the order in progress.
  const cards = new CardDrag({ cols: () => cols, rects: () => rects, point: (e) => point(e), board: () => board });
  const shownCols = $derived(cards.shown(cols));

  const shown = $derived(
    selected?.kind === "card" && [...cols.who, ...cols.where, ...cols.via].some((c) => c.key === selected.key)
      ? selected.key
      : null,
  );
  const lit = $derived(litBy(selected, arrows));

  let board = $state<HTMLElement>();
  let rects = $state<Record<string, Rect>>({});

  function measure() {
    if (!board) return;
    const origin = board.getBoundingClientRect();
    const next: Record<string, Rect> = {};
    for (const el of board.querySelectorAll<HTMLElement>("[data-key]")) {
      next[el.dataset.key!] = rectWithin(el.getBoundingClientRect(), origin);
    }
    // A poll that moved nothing keeps the rects, so the edges are not drawn again.
    const keys = Object.keys(next);
    const same = keys.length === Object.keys(rects).length && keys.every((k) => {
      const a = rects[k];
      const b = next[k];
      return a && a.x === b.x && a.y === b.y && a.w === b.w && a.h === b.h;
    });
    if (!same) rects = next;
  }

  // Cards move whenever the model or their order changes; measure once the DOM is updated.
  $effect(() => {
    void shownCols;
    measure();
    // `animate:flip` moves cards for 150 ms: the rects read now are mid-flight, so read again once it is over.
    const settled = setTimeout(measure, 170);
    return () => clearTimeout(settled);
  });

  $effect(() => {
    if (!board) return;
    const observer = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(measure);
    observer?.observe(board);
    window.addEventListener("resize", measure);
    return () => {
      observer?.disconnect();
      window.removeEventListener("resize", measure);
    };
  });

  function pick(key: string) {
    // The click that ends a drag selects nothing.
    if (!cards.consumeClick() && shown !== key) onselect({ kind: "card", key });
  }

  const point = (e: PointerEvent): Point => {
    const origin = board!.getBoundingClientRect();
    return { x: e.clientX - origin.left, y: e.clientY - origin.top };
  };
  const usable = (e: PointerEvent) => e.isPrimary && e.button === 0 && !narrow();

  /** A link drag and a card drag exclude each other: the one that starts clears the other. */
  function startLink(key: string, e: PointerEvent) {
    if (!usable(e)) return;
    e.preventDefault();
    cards.cancel();
    linking.press(key, e);
  }

  function grab(link: Connection, e: PointerEvent) {
    if (!usable(e)) return;
    e.preventDefault();
    cards.cancel();
    linking.grab(link, e);
  }

  function startOrder(key: string, e: PointerEvent) {
    // A clicked port is followed: this press is the click that ends it.
    if (linking.drag?.following) return;
    cards.start(key, e, shownCols);
    if (cards.drag) linking.cancel();
  }

  function pointerMove(e: PointerEvent) {
    cards.moveTo(e);
    linking.move(e);
  }

  function pointerUp(e: PointerEvent) {
    cards.end(e);
    linking.release(e);
  }

  /** A click while a clicked port is followed finishes or cancels that link, and does nothing else. */
  function clickFirst(e: MouseEvent) {
    if (e.target instanceof Element && e.target.closest(".noodle-hit")) return;
    if (!linking.click(e)) return;
    e.preventDefault();
    e.stopPropagation();
  }

  /** Leaving the window or the tab ends a drag: its release may never come back. */
  const cancel = () => {
    linking.cancel();
    cards.cancel();
  };
  const hidden = () => document.visibilityState === "hidden" && cancel();

  /**
   * One Escape closes one thing: a drag first (taken before an open panel
   * sees it), then the panel, then the selection.
   */
  function escapeFirst(e: KeyboardEvent) {
    if (e.key !== "Escape") {
      cards.forget();
      return;
    }
    if (noodles || e.defaultPrevented || !(drag || cards.drag)) return;
    e.preventDefault();
    cancel();
  }

  function keyLast(e: KeyboardEvent) {
    if (e.defaultPrevented) return;
    if (e.key === "Escape") {
      if (selected) onselect(null);
    } else if (e.altKey && (e.key === "ArrowUp" || e.key === "ArrowDown") && shown) {
      if (e.target instanceof Element && e.target.closest("input, textarea, select")) return;
      e.preventDefault();
      cards.step(shown, e.key === "ArrowUp" ? -1 : 1, shownCols);
    }
  }

  /** A click on the empty board, not on a card, an arrow, a port or a button, clears the selection. */
  function boardClick(e: MouseEvent) {
    if (cards.consumeClick()) return;
    if (e.target instanceof Element && e.target.closest("[data-key], .hit, .port, .trash, .grab, button")) return;
    if (selected) onselect(null);
  }

  const ghost = $derived(cards.drag?.moved ? cards.drag : null);
  const ghostCard = $derived(ghost ? [...cols.who, ...cols.where, ...cols.via].find((c) => c.key === ghost.key) : undefined);
</script>

<svelte:window
  onkeydowncapture={escapeFirst}
  onkeydown={keyLast}
  onpointerdown={() => cards.forget()}
  onpointermove={pointerMove}
  onpointerup={pointerUp}
  onpointercancel={(e) => (drag?.pointer === e.pointerId || cards.ours(e)) && cancel()}
  onblur={cancel}
  onclickcapture={clickFirst}
/>

<svelte:document onvisibilitychange={hidden} />

{#snippet column(c: Column, title: string, port: boolean, add: "group" | "destination" | "vpn")}
  <ColumnView
    column={c}
    {title}
    cards={shownCols[c]}
    {routes}
    selected={shown}
    {port}
    lifted={cards.lifted(c)}
    linkTarget={drag?.target ?? null}
    linkOk={linking.ok}
    reorderable={cards.reordered(c)}
    onselect={pick}
    {onopen}
    onroute={(id) => onselect({ kind: "card", key: destinationKey(id) })}
    onport={startLink}
    onbody={startOrder}
    onreset={() => cards.reset(c)}
    add={onadd ? { label: t(add === "group" ? "map.addGroup" : add === "destination" ? "map.addDestination" : "map.addVpn"), onadd: () => onadd(add) } : undefined}
  />
{/snippet}

{#if linking.hint}
  <p class="hint" role="alert">
    {linking.hint()}
    <button type="button" aria-label={t("map.hintClose")} onclick={() => linking.closeHint()}>×</button>
  </p>
{/if}
<!-- Clicking the empty board clears the selection; the keyboard does it with Escape. -->
<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
<div class="board" class:dragging={linking.active || cards.drag?.moved} bind:this={board} onclick={boardClick}>
  <Edges
    links={arrows}
    {noodles}
    {rects}
    {lit}
    {selected}
    {titles}
    {names}
    pending={linking.path}
    {onselect}
    onremove={(c) => linking.remove(c)}
    ongrab={grab}
  />
  <div class="columns">
    {@render column("who", t("map.who"), true, "group")}
    {@render column("where", t("map.where"), true, "destination")}
    {@render column("via", t("map.via"), false, "vpn")}
  </div>
  {#if ghost && ghostCard}
    <div
      class="lifted"
      aria-hidden="true"
      inert
      style:left="{ghost.origin.x}px"
      style:top="{ghost.origin.y}px"
      style:width="{ghost.origin.w}px"
      style:transform="translate({ghost.at.x - ghost.start.x}px, {ghost.at.y - ghost.start.y}px) rotate(1.5deg)"
    >
      <Card card={ghostCard} routes={[]} selected={false} port={false} target={false} ghost onselect={() => {}} onopen={() => {}} onroute={() => {}} onport={() => {}} onbody={() => {}} />
    </div>
  {/if}
</div>

<style>
  .hint {
    margin: 0 0 6px;
    font-size: var(--text-size-md);
    color: var(--danger);
  }
  .hint button {
    margin-left: 6px;
    font: inherit;
    color: inherit;
    background: none;
    border: 0;
    cursor: pointer;
  }
  .board {
    position: relative;
    isolation: isolate;
    padding: 12px;
    border-radius: var(--board-radius);
    box-shadow: inset 0 0 0 1px var(--line);
    background-image: radial-gradient(var(--grid) 1px, transparent 1px);
    background-size: 15px 15px;
  }
  .dragging {
    user-select: none;
    cursor: grabbing;
  }
  .columns {
    position: relative;
    display: grid;
    grid-template-columns: minmax(0, 1.12fr) minmax(0, 1fr) minmax(0, 0.82fr);
    column-gap: clamp(96px, 8vw, 120px);
    /* Arrows in the gaps stay clickable; cards take clicks back. */
    pointer-events: none;
  }
  .lifted {
    position: absolute;
    z-index: 2;
    pointer-events: none;
  }
  /* The board prefix outranks the cards' own `grab` and the port's `crosshair`, whatever the CSS order. */
  .board.dragging :global(*) {
    cursor: grabbing;
  }
  @media (max-width: 900px) {
    .columns {
      grid-template-columns: minmax(0, 1fr);
      row-gap: 20px;
    }
  }
</style>
