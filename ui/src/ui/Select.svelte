<script lang="ts">
  import Icon from "./Icon.svelte";

  interface Props {
    value: string;
    id?: string;
    /** The accessible name, for a select without a visible label. */
    label?: string;
    options: { value: string; label: string; disabled?: boolean }[];
    disabled?: boolean;
    onchange?: (e: Event) => void;
  }
  let { value = $bindable(), id, label, options, disabled = false, onchange }: Props = $props();
</script>

<span class="wrap">
  <select {id} aria-label={label} {disabled} bind:value {onchange}>
    {#each options as o (o.value)}<option value={o.value} disabled={o.disabled}>{o.label}</option>{/each}
  </select>
  <span class="arrow"><Icon name="chevron" size={16} /></span>
</span>

<style>
  .wrap {
    position: relative;
    display: block;
  }
  select {
    appearance: none;
    width: 100%;
    height: 32px;
    padding: 0 32px 0 8px;
    border: 1px solid transparent;
    border-radius: var(--radius-field);
    background: var(--field);
    color: var(--text);
    font: inherit;
    outline: none;
    cursor: pointer;
  }
  select:focus {
    background: var(--field-focus);
    border-color: var(--focus);
  }
  select:disabled {
    opacity: 0.5;
    cursor: default;
  }
  .arrow {
    position: absolute;
    right: 8px;
    top: 0;
    height: 32px;
    display: flex;
    align-items: center;
    color: var(--muted);
    pointer-events: none;
  }
</style>
