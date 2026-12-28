<script lang="ts">
  import type { Snippet } from "svelte";
  import { t } from "../lib/i18n";

  interface Props {
    label: string;
    value?: string;
    /** A list instead of a value: one item per line, the first few until expanded. */
    items?: string[];
    highlight?: boolean;
    children?: Snippet;
  }
  let { label, value, items, highlight = false, children }: Props = $props();

  /** How many items a collapsed list shows before the "more" button. */
  const SHOWN = 5;
  let open = $state(false);
  const hidden = $derived(items ? Math.max(0, items.length - SHOWN) : 0);
  const shown = $derived(items && !open ? items.slice(0, SHOWN) : items);
</script>

<div class="kv" class:list={items}>
  <span class="label">{label}</span>
  {#if shown}
    <span class="value items">
      {#each shown as item, i (i)}<span class="item">{item}</span>{:else}<span>—</span>{/each}
      {#if hidden > 0}
        <button type="button" class="link" onclick={() => (open = !open)}>
          {open ? t("list.collapse") : t("list.more", { n: hidden })}
        </button>
      {/if}
    </span>
  {:else}
    <span class="value" class:highlight title={value}>
      {#if children}{@render children()}{:else}{value}{/if}
    </span>
  {/if}
</div>

<style>
  .kv {
    display: flex;
    justify-content: space-between;
    gap: 12px;
    min-width: 0;
  }
  .kv.list {
    align-items: flex-start;
  }
  .label {
    flex: none;
    color: var(--muted);
  }
  .value {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--text);
    font-variant-numeric: tabular-nums;
  }
  .highlight {
    color: var(--accent);
  }
  .items {
    display: flex;
    flex-direction: column;
    align-items: flex-end;
    gap: 2px;
    white-space: normal;
    text-align: right;
  }
  .item {
    overflow-wrap: anywhere;
  }
  .link {
    padding: 0;
    border: 0;
    background: none;
    color: var(--focus);
    font: inherit;
    font-size: var(--text-size-sm);
    cursor: pointer;
  }
  .link:hover {
    text-decoration: underline;
  }
</style>
