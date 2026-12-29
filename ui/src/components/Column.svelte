<script lang="ts">
  import { flip } from "svelte/animate";
  import type { Column } from "../lib/model/model";
  import { t } from "../lib/i18n";
  import type { CardView } from "../lib/model/model";
  import IconButton from "../ui/IconButton.svelte";
  import Card from "./Card.svelte";

  interface Props {
    column: Column;
    title: string;
    /** The cards in the order to show. */
    cards: CardView[];
    /** Each card's links written out; `{ id, text }` lines for narrow screens. */
    routes: Record<string, { id: number; text: string }[]>;
    selected: string | null;
    /** Cards of this column have ports: arrows may leave them. */
    port: boolean;
    /** The card being dragged by its body shows as a dashed slot of its height. */
    lifted: { key: string; height: number } | null;
    /** The card a dragged link would land on, and every card that may take it. */
    linkTarget: string | null;
    linkOk: Set<string> | null;
    /** The saved order of this column differs from the model's: show «↺». */
    reorderable: boolean;
    onselect: (key: string) => void;
    onopen: (key: string) => void;
    onroute: (id: number) => void;
    onport: (key: string, e: PointerEvent) => void;
    onbody: (key: string, e: PointerEvent) => void;
    onreset: () => void;
    /** The label of the «+» card ending the column and what it adds. */
    add?: { label: string; onadd: () => void };
  }
  let { column, title, cards, routes, selected, port, lifted, linkTarget, linkOk, reorderable, onselect, onopen, onroute, onport, onbody, onreset, add }: Props =
    $props();
</script>

<section data-column={column}>
  <div class="head">
    <h2>{title}</h2>
    {#if reorderable}
      <span class="reset"><IconButton icon="reset" label={t("map.resetColumn")} size="sm" onclick={onreset} /></span>
    {/if}
  </div>
  {#each cards as card (card.key)}
    <div class="item" animate:flip={{ duration: 150 }}>
      {#if lifted?.key === card.key}
        <div class="slot" data-key={card.key} style:height="{lifted.height}px"></div>
      {:else}
        <Card
          {card}
          routes={routes[card.key] ?? []}
          selected={selected === card.key}
          {port}
          onselect={() => onselect(card.key)}
          onopen={() => onopen(card.key)}
          {onroute}
          ok={linkOk?.has(card.key) ?? false}
          target={linkTarget === card.key}
          onport={(e) => onport(card.key, e)}
          onbody={(e) => onbody(card.key, e)}
        />
      {/if}
    </div>
  {/each}
  {#if add}
    <button type="button" class="add" onclick={add.onadd}>{add.label}</button>
  {/if}
</section>

<style>
  section {
    position: relative;
    display: flex;
    flex-direction: column;
    gap: 12px;
    min-width: 0;
    padding: 12px;
  }
  /* The well sits under the arrows and the cards (the board isolates its stacking). */
  section::before {
    content: "";
    position: absolute;
    inset: 0;
    z-index: -1;
    background: var(--well);
    border: 1px solid var(--well-border);
    border-radius: var(--board-radius);
  }
  /* Narrow screens keep the plain list. */
  @media (max-width: 900px) {
    section {
      padding: 0;
    }
    section::before {
      display: none;
    }
  }
  /* Arrows in the gaps stay clickable; cards take clicks back. */
  section > :global(*) {
    pointer-events: auto;
  }
  .head {
    display: flex;
    align-items: center;
    gap: 6px;
    margin: 0 0 2px;
  }
  /* The tap area reaches past the heading line, so a column with the button stands as high as one without. */
  .reset {
    display: flex;
    margin-block: -4px;
  }
  h2 {
    margin: 0;
    font-size: var(--text-size-sm);
    font-weight: 650;
    color: var(--muted);
  }
  .slot {
    box-sizing: border-box;
    border: 2px dashed var(--accent);
    border-radius: var(--radius-surface);
    background: color-mix(in srgb, var(--accent) 8%, transparent);
  }
  .add {
    padding: 8px 12px;
    font: inherit;
    font-size: var(--text-size-base);
    color: var(--muted);
    background: none;
    border: 1px dashed var(--line);
    border-radius: var(--radius-surface);
    cursor: pointer;
  }
  .add:hover,
  .add:focus-visible {
    color: var(--text);
    border-color: var(--muted);
  }
</style>
