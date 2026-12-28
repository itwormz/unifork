<script lang="ts">
  import { t } from "../lib/i18n";
  import Icon from "./Icon.svelte";

  type Item = { value: string; label: string };
  interface Props {
    items: Item[];
    available: Item[];
    label: string;
    addLabel: string;
    disabled?: boolean;
    onadd: (value: string) => void;
    onremove: (value: string) => void;
  }
  let { items, available, label, addLabel, disabled = false, onadd, onremove }: Props = $props();

  function pick(e: Event & { currentTarget: HTMLSelectElement }) {
    const select = e.currentTarget;
    if (select.value) onadd(select.value);
    select.value = "";
  }
</script>

<div class="chips" role="group" aria-label={label}>
  {#each items as item (item.value)}
    <span class="chip">
      <span class="name" title={item.label}>{item.label}</span>
      <button type="button" aria-label={t("kit.removeItem", { name: item.label })} {disabled} onclick={() => onremove(item.value)}>
        <Icon name="close" size={12} />
      </button>
    </span>
  {/each}
  {#if available.length}
    <select class="add" aria-label={addLabel} {disabled} value="" onchange={pick}>
      <option value="">{addLabel}</option>
      {#each available as a (a.value)}<option value={a.value}>{a.label}</option>{/each}
    </select>
  {/if}
</div>

<style>
  .chips {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
    min-height: 32px;
    padding: 2px 6px;
    border-radius: var(--radius-field);
    background: var(--field);
  }
  .chip {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    max-width: 100%;
    padding: 2px 4px 2px 8px;
    border-radius: var(--radius-inner);
    background: var(--seg-on);
    color: var(--text);
    font-size: var(--text-size-sm);
  }
  .name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .chip button {
    display: inline-flex;
    padding: 2px;
    border: 0;
    border-radius: var(--radius-inner);
    background: transparent;
    color: var(--muted);
    cursor: pointer;
  }
  .chip button:hover {
    color: var(--text);
  }
  .chip button:focus-visible,
  .add:focus-visible {
    outline: 2px solid var(--focus);
  }
  .add {
    appearance: none;
    width: auto;
    max-width: 100%;
    border: 0;
    background: transparent;
    color: var(--accent);
    font: inherit;
    cursor: pointer;
  }
  .add:disabled {
    opacity: 0.5;
    cursor: default;
  }
</style>
