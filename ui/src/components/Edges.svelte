<script lang="ts">
  import { edgePath, linkSpots, type Rect } from "../lib/board/edges";
  import SpaghettiEdges from "./SpaghettiEdges.svelte";
  import { t } from "../lib/i18n";
  import { INACTIVE, destinationName } from "../lib/model/model";
  import { linkKey, type Connection, type Link, type Selection } from "../lib/model/links";

  interface Props {
    links: Link[];
    noodles?: (eaten: number, total: number, finished: boolean) => void;
    /** Card rects in board coordinates, by card key. */
    rects: Record<string, Rect>;
    /** Keys of the links to stand out (`linkKey`); the others fade. `null` when nothing is selected. */
    lit: Set<string> | null;
    selected: Selection | null;
    /** Destination names by id. */
    titles: Record<number, string>;
    /** Card titles by card key, to name both ends of a link. */
    names: Record<string, string>;
    /** The path of a link being drawn, `null` when none. */
    pending?: string | null;
    onselect: (s: Selection) => void;
    onremove: (c: Connection) => void;
    /** The handle at the loose end of a link was pressed. */
    ongrab: (c: Connection, e: PointerEvent) => void;
  }
  let { links, noodles, rects, lit, selected, titles, names, pending = null, onselect, onremove, ongrab }: Props = $props();

  type Spot = { x: number; y: number };
  type Drawn = Link & { d: string; id: string; handle: Spot; middle: Spot; shieldAt: Spot; orderAt: Spot };

  const placed = $derived(
    links.flatMap((l) => {
      const from = rects[l.from];
      const to = rects[l.to];
      if (!from || !to) return [];
      return [{ link: l, from, to, id: linkKey(l.conn) }];
    }),
  );
  const drawn: Drawn[] = $derived(placed.map(({ link, from, to, id }) => ({
    ...link, id, d: edgePath(from, to), ...linkSpots(from, to, link.conn.exit !== undefined),
  })));
  const colors = $derived([...new Set(drawn.map((l) => l.color))]);
  const marker = (color: string) => `arrow-${colors.indexOf(color)}`;
  const shines = (l: Drawn) => lit !== null && lit.has(l.id);
  const dashed = (l: Drawn) => l.standby || l.color === INACTIVE;
  const chosen = (l: Drawn) => selected?.kind === "link" && linkKey(selected.link) === l.id;
  /** Touch has no hover: the trash and the handle work on the selected link only. */
  const blind = (l: Drawn) => typeof matchMedia === "function" && matchMedia("(hover: none)").matches && !chosen(l);
  /** The link whose line or trash the keyboard is on: its trash and handle show, as when hovered. */
  let focused = $state<string | null>(null);
  /** Only the keyboard's focus shows them: a click that focuses the line is not a request for the trash. */
  const keyboard = (e: FocusEvent) => {
    try {
      return (e.currentTarget as Element).matches(":focus-visible");
    } catch {
      return true;
    }
  };
  /** The link under the mouse; touch has no hover, so it never sets it. */
  let hovered = $state<string | null>(null);
  /** The link whose trash is under the mouse or the keyboard: it stands out alone, so the click's target is plain. */
  let doomed = $state<string | null>(null);
  /** The one link that shows its trash and handle: hovered, else focused, else the selected one. */
  const active = $derived(hovered ?? focused);
  const controls = (l: Drawn) => (active === null ? chosen(l) : active === l.id);
  const faded = (l: Drawn) => (doomed !== null ? doomed !== l.id : lit !== null && !shines(l));
  const enter = (e: PointerEvent, l: Drawn) => {
    if (e.pointerType !== "touch") hovered = l.id;
  };
  const leave = (l: Drawn) => {
    if (hovered === l.id) hovered = null;
  };
  // A removed link's trash gets no pointerleave or blur: what pointed at it goes with it.
  $effect(() => {
    const ids = new Set(drawn.map((l) => l.id));
    if (hovered !== null && !ids.has(hovered)) hovered = null;
    if (doomed !== null && !ids.has(doomed)) doomed = null;
    if (focused !== null && !ids.has(focused)) focused = null;
  });
  const ends = (l: Drawn) => ({ from: names[l.from] ?? l.from, to: names[l.to] ?? l.to });
  const pick = (l: Drawn) => onselect({ kind: "link", link: l.conn });

  function key(e: KeyboardEvent, act: () => void) {
    if (e.key !== "Enter" && e.key !== " ") return;
    e.preventDefault();
    e.stopPropagation();
    act();
  }
</script>

<svg class="edges">
  {#if noodles}
    <SpaghettiEdges routes={placed} onprogress={noodles} />
  {:else}
    <defs>
      {#each colors as color (color)}
        <marker
          id={marker(color)}
          viewBox="0 0 10 10"
          refX="9"
          refY="5"
          markerUnits="userSpaceOnUse"
          markerWidth="10"
          markerHeight="10"
          orient="auto"
        >
          <path d="M 0 0 L 10 5 L 0 10 z" style:fill={color} />
        </marker>
      {/each}
    </defs>
    <!-- A segment of a destination with unapplied changes: a thin dotted outline under the arrow. -->
    {#each drawn.filter((l) => l.draft) as l (l.id)}
      <path
        class="mark"
        class:dim={faded(l)}
        d={l.d}
        style:stroke={l.color}
        data-from={l.from}
        data-to={l.to}
      />
    {/each}
    {#each drawn as l (l.id)}
      <!-- svelte-ignore a11y_no_static_element_interactions -->
      <g
        class="link"
        class:chosen={chosen(l)}
        data-from={l.from}
        data-to={l.to}
        onpointerenter={(e) => enter(e, l)}
        onpointerleave={() => leave(l)}
      >
        {#if doomed === l.id}<path class="halo" d={l.d} />{/if}
        <path
          class="line"
          class:dashed={dashed(l)}
          class:draft={l.draft}
          class:dim={faded(l)}
          class:lit={shines(l) || active === l.id}
          d={l.d}
          style:stroke={l.color}
          marker-end="url(#{marker(l.color)})"
          data-from={l.from}
          data-to={l.to}
        />
        <path
          class="hit"
          d={l.d}
          data-from={l.from}
          data-to={l.to}
          role="button"
          tabindex="0"
          aria-label={destinationName(l.conn.destination, titles)}
          onclick={() => pick(l)}
          onkeydown={(e) => key(e, () => pick(l))}
          onfocus={(e) => keyboard(e) && (focused = l.id)}
          onblur={() => (focused = null)}
        />
        <!-- Only the end away from the destination can be moved: the move then edits one destination. -->
        <!-- svelte-ignore a11y_no_static_element_interactions -->
        <circle class="grab" class:shown={controls(l)} cx={l.handle.x} cy={l.handle.y} r="5" onpointerdown={(e) => !blind(l) && ongrab(l.conn, e)}>
          <title>{t("map.grabEnd")}</title>
        </circle>
        {#if l.shield && l.conn.exit !== undefined}
          <g class="shield" transform="translate({l.shieldAt.x} {l.shieldAt.y})">
            <circle r="10" style:stroke={l.color} />
            <text text-anchor="middle" dy="4">&#x1F6E1;</text>
            <title>{t("map.shield")}</title>
          </g>
        {/if}
        {#if l.order !== null}
          <g class="order-badge" transform="translate({l.orderAt.x} {l.orderAt.y})">
            <circle r="9" />
            <text class="order" text-anchor="middle" dy="4">{l.order}</text>
          </g>
        {/if}
      </g>
    {/each}
    <!-- The trashes lie above every line: a neighbour's line must not take the pointer off a shown trash. -->
    {#each drawn as l (l.id)}
      <!-- svelte-ignore a11y_no_static_element_interactions -->
      <g
        class="trash"
        class:shown={controls(l)}
        data-from={l.from}
        data-to={l.to}
        transform="translate({l.middle.x} {l.middle.y})"
        role="button"
        tabindex="0"
        aria-label={t("map.removeLink", ends(l))}
        onclick={(e) => {
          e.stopPropagation();
          if (!blind(l)) onremove(l.conn);
        }}
        onkeydown={(e) => key(e, () => onremove(l.conn))}
        onpointerenter={(e) => {
          enter(e, l);
          if (e.pointerType !== "touch") doomed = l.id;
        }}
        onpointerleave={() => {
          leave(l);
          if (doomed === l.id) doomed = null;
        }}
        onfocus={(e) => {
          if (!keyboard(e)) return;
          focused = l.id;
          doomed = l.id;
        }}
        onblur={() => {
          focused = null;
          doomed = null;
        }}
      >
        <circle r="12" />
        <text text-anchor="middle" dy="4">&#x1F5D1;</text>
        <title>{t("map.removeLink", ends(l))}</title>
      </g>
    {/each}
  {/if}
  {#if pending}<path class="pending" d={pending} />{/if}
</svg>

<style>
  .edges {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    overflow: visible;
    pointer-events: none;
  }
  .line {
    fill: none;
    stroke-width: 2;
    transition: opacity 0.15s;
  }
  .dashed {
    stroke-dasharray: 5 4;
  }
  .mark {
    fill: none;
    stroke-width: 8;
    stroke-dasharray: 1.5 3.5;
    opacity: 0.45;
    transition: opacity 0.15s;
  }
  .mark.dim {
    opacity: 0.1;
  }
  .pending {
    fill: none;
    stroke: var(--accent);
    stroke-width: 2;
    stroke-dasharray: 6 4;
  }
  .lit {
    stroke-width: 3;
  }
  .dim {
    opacity: 0.2;
  }
  .hit {
    fill: none;
    stroke: transparent;
    stroke-width: 14;
    pointer-events: stroke;
    cursor: pointer;
  }
  .link > .order-badge {
    pointer-events: none;
  }
  .shield circle,
  .order-badge circle {
    fill: var(--card);
    stroke-width: 1;
  }
  .order-badge circle {
    fill: var(--warning);
    stroke: var(--well);
    stroke-width: 3;
  }
  .order {
    font: 700 var(--text-size-sm) system-ui, sans-serif;
    fill: var(--on-warning);
  }
  .shield text,
  .trash text {
    font-size: var(--text-size-base);
  }
  /* The trash and the handle are there, and take the pointer, only while shown: hovered, focused or selected link. */
  .grab,
  .trash {
    opacity: 0;
    pointer-events: none;
    transition: opacity 0.15s;
  }
  .grab {
    fill: var(--card);
    stroke: var(--accent);
    stroke-width: 2;
    cursor: grab;
  }
  .trash {
    cursor: pointer;
  }
  .trash circle {
    fill: var(--card);
    stroke: var(--danger);
  }
  .shown,
  .trash:focus-visible {
    opacity: 1;
    pointer-events: all;
  }
  /* The link a trash would remove: a red glow under its line. */
  .halo {
    fill: none;
    stroke: var(--danger);
    stroke-width: 9;
    stroke-opacity: 0.35;
    stroke-linecap: round;
  }
  .trash:focus-visible {
    outline: none;
  }
  .hit:focus-visible {
    outline: none;
    stroke: var(--accent);
    stroke-opacity: 0.35;
  }
  @media (max-width: 900px) {
    .edges {
      display: none;
    }
  }
</style>
