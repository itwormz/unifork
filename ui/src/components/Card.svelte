<script lang="ts">
  import type { CardView } from "../lib/model/model";
  import Icon from "../ui/Icon.svelte";

  interface Props {
    card: CardView;
    /** The card's links written out, one line per destination; shown instead of arrows on narrow screens. */
    routes: { id: number; text: string }[];
    selected: boolean;
    /** A port circle on the right edge, where arrows leave the card. */
    port: boolean;
    /** A click on the face selects the card; a double click opens its editor. */
    onselect: () => void;
    onopen: () => void;
    /** A route line was clicked: go to its destination. */
    onroute: (id: number) => void;
    /** A dragged link may be dropped here: the card is marked, and lit under the pointer. */
    ok?: boolean;
    target: boolean;
    /** A pointer pressed on the port (drag to connect) or on the body (drag to reorder). */
    onport: (e: PointerEvent) => void;
    onbody: (e: PointerEvent) => void;
    /** The copy that follows the pointer while the card is dragged: no key, no events. */
    ghost?: boolean;
  }
  let { card, routes, selected, port, onselect, onopen, onroute, ok = false, target, onport, onbody, ghost = false }: Props = $props();
</script>

<!-- The card face and its route lines are sibling buttons: a button cannot hold another. -->
<div
  class="card {card.tone}"
  class:draft={card.draft}
  class:selected
  class:target
  class:target-ok={ok}
  class:ghost
  data-key={ghost ? undefined : card.key}
  style:--stripe={card.color ?? undefined}
>
  <button type="button" class="face" aria-pressed={selected} onclick={onselect} ondblclick={onopen} onpointerdown={onbody}>
    <strong>{card.title}</strong>
    <small>{card.subtitle}</small>
    {#if card.detail}<small class="detail">{card.detail}</small>{/if}
    {#if card.badges.length || card.alerts?.length}
      <span class="badges">
        {#each card.alerts ?? [] as alert (alert)}<span class="badge alert"><Icon name="warning" size={12} />{alert}</span>{/each}
        {#each card.badges as badge (badge)}<span class="badge">{badge}</span>{/each}
      </span>
    {/if}
  </button>
  {#if routes.length}
    <span class="routes">
      {#each routes as route, i (i)}
        <button type="button" class="route" onclick={() => onroute(route.id)}>{route.text}</button>
      {/each}
    </span>
  {/if}
  <!-- Pointer only: the keyboard way to a new link is the links section of the drawer. -->
  {#if port}<span class="port" aria-hidden="true" onpointerdown={onport}></span>{/if}
</div>

<style>
  .card {
    position: relative;
    display: block;
    width: 100%;
    background: var(--card);
    border: 1px solid var(--line);
    border-left: 3px solid var(--stripe, var(--line));
    border-radius: var(--radius-surface);
    box-shadow: var(--shadow-card);
    overflow-wrap: anywhere;
  }
  button {
    display: block;
    width: 100%;
    margin: 0;
    text-align: left;
    font: inherit;
    color: inherit;
    background: none;
    border: 0;
    cursor: grab;
  }
  .face {
    user-select: none;
    padding: 8px 12px;
  }
  button:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
  .ghost {
    box-shadow: var(--shadow-lift);
  }
  .selected {
    box-shadow: 0 0 0 2px var(--stripe, var(--accent));
  }
  .target-ok {
    box-shadow: 0 0 0 2px color-mix(in srgb, var(--accent) 45%, transparent);
  }
  .target {
    box-shadow: 0 0 0 3px var(--accent);
  }
  .draft {
    border-style: dashed;
    border-left-style: solid;
  }
  .warn {
    background: var(--warn-card);
    border-color: var(--warning);
  }
  .muted {
    opacity: 0.63;
  }
  .muted.selected {
    opacity: 1;
  }
  strong {
    display: block;
    font-size: var(--text-size-base);
  }
  small {
    display: block;
    margin-top: 4px;
    font-size: var(--text-size-sm);
    color: var(--muted);
  }
  .detail {
    margin-top: 1px;
    font-variant-numeric: tabular-nums;
  }
  .badges {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
    margin-top: 4px;
  }
  .badge {
    padding: 1px 6px;
    border-radius: var(--radius-inner);
    font-size: var(--text-size-sm);
    font-weight: 650;
    background: var(--seg);
  }
  .warn .badge,
  .badge.alert {
    color: var(--warning);
  }
  .badge.alert {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    background: var(--warn-card);
  }
  .routes {
    display: none;
    padding: 0 12px 8px;
    font-size: var(--text-size-sm);
    color: var(--muted);
  }
  .route {
    cursor: pointer;
    padding: 4px 0;
    text-decoration: underline dotted;
  }
  .port {
    position: absolute;
    top: 50%;
    right: -7px;
    width: 14px;
    height: 14px;
    transform: translateY(-50%);
    border: 2px solid var(--stripe, var(--muted));
    border-radius: 50%;
    background: var(--card);
    cursor: crosshair;
    touch-action: none;
  }
  /* A larger area to grab than the circle, for touch. */
  .port::before {
    content: "";
    position: absolute;
    inset: -8px;
  }
  @media (max-width: 900px) {
    .routes {
      display: block;
    }
    .port {
      display: none;
    }
  }
</style>
