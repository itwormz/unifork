<script lang="ts">
  import type { Snippet } from "svelte";

  interface Props {
    label: string;
    value?: string;
    highlight?: boolean;
    children?: Snippet;
  }
  let { label, value, highlight = false, children }: Props = $props();
</script>

<div class="kv">
  <span class="label">{label}</span>
  <span class="value" class:highlight title={value}>
    {#if children}{@render children()}{:else}{value}{/if}
  </span>
</div>

<style>
  .kv {
    display: flex;
    justify-content: space-between;
    gap: 12px;
    min-width: 0;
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
</style>
