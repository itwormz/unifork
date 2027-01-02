<script lang="ts">
  import { tick } from "svelte";
  import { t } from "../lib/i18n";
  import Icon from "./Icon.svelte";

  interface Props {
    items: { key: string; label: string; status?: "ok" | "down" | "off"; highlight?: boolean; /** Shown after the name, not part of its accessible name. */ marker?: string }[];
    label: string;
    disabled?: boolean;
    onmove: (from: number, to: number) => void;
    onremove: (key: string) => void;
  }
  let { items, label, disabled = false, onmove, onremove }: Props = $props();

  let dragging: number | null = $state(null);
  let list: HTMLOListElement;

  /** Moves a row and keeps the keyboard on the same control of the moved row. */
  async function step(i: number, to: number, act: "up" | "down") {
    onmove(i, to);
    await tick();
    const row = list.children[to];
    const same = row?.querySelector<HTMLButtonElement>(`[data-act="${act}"]`);
    (same && !same.disabled ? same : row?.querySelector<HTMLButtonElement>(`[data-act="${act === "up" ? "down" : "up"}"]:not(:disabled)`))?.focus();
  }
</script>

<ol aria-label={label} bind:this={list}>
  {#each items as item, i (item.key)}
    <li
      draggable={!disabled && items.length > 1}
      ondragstart={(e) => {
        dragging = i;
        // Firefox starts no drag without data.
        e.dataTransfer?.setData("text/plain", item.key);
      }}
      ondragend={() => (dragging = null)}
      ondragover={(e) => dragging !== null && e.preventDefault()}
      ondrop={(e) => {
        e.preventDefault();
        if (dragging !== null && dragging !== i) onmove(dragging, i);
        dragging = null;
      }}
    >
      <span class="n">{i + 1}</span>
      <span class="dot {item.status ?? 'off'}"></span>
      <span class={["name", { highlight: item.highlight }]} title={item.label}>{item.label}{#if item.marker}{" · "}{item.marker}{/if}</span>
      <span class="tools">
        <button type="button" aria-label={t("kit.moveUp", { name: item.label })} title={t("kit.up")} data-act="up" disabled={disabled || i === 0} onclick={() => step(i, i - 1, "up")}>
          <Icon name="up" size={16} />
        </button>
        <button
          type="button"
          aria-label={t("kit.moveDown", { name: item.label })}
          title={t("kit.down")}
          data-act="down"
          disabled={disabled || i === items.length - 1}
          onclick={() => step(i, i + 1, "down")}
        >
          <Icon name="down" size={16} />
        </button>
        <button type="button" aria-label={t("kit.removeItem", { name: item.label })} title={t("kit.remove")} {disabled} onclick={() => onremove(item.key)}>
          <Icon name="close" size={16} />
        </button>
      </span>
      <span class="grip" aria-hidden="true"><Icon name="grip" size={16} /></span>
    </li>
  {/each}
</ol>

<style>
  ol {
    display: flex;
    flex-direction: column;
    gap: 6px;
    margin: 0;
    padding: 0;
    list-style: none;
  }
  li {
    display: flex;
    align-items: center;
    gap: 8px;
    height: 32px;
    padding: 0 8px;
    border-radius: var(--radius-item);
    background: var(--field);
  }
  li[draggable="true"] {
    cursor: grab;
  }
  .n {
    display: grid;
    place-items: center;
    flex: none;
    width: 18px;
    height: 18px;
    border-radius: 50%;
    background: var(--seg-on);
    color: var(--muted);
    font-size: var(--text-size-xs);
    font-variant-numeric: tabular-nums;
  }
  .dot {
    flex: none;
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--cb-off);
  }
  .dot.ok {
    background: var(--ok);
  }
  .dot.down {
    background: var(--danger);
  }
  .name {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .name.highlight {
    color: var(--focus);
  }
  .tools {
    display: flex;
    opacity: 0;
  }
  @media (hover: none) {
    .tools {
      opacity: 1;
    }
  }
  li:hover .tools,
  li:focus-within .tools {
    opacity: 1;
  }
  .tools button {
    display: inline-flex;
    padding: 2px;
    border: 0;
    border-radius: var(--radius-inner);
    background: transparent;
    color: var(--muted);
    cursor: pointer;
  }
  .tools button:hover:not(:disabled) {
    color: var(--text);
  }
  .tools button:focus-visible {
    outline: 2px solid var(--focus);
  }
  .tools button:disabled {
    opacity: 0.35;
    cursor: default;
  }
  .grip {
    display: inline-flex;
    color: var(--cb-off);
  }
</style>
