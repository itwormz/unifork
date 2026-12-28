<script lang="ts">
  interface Props {
    checked: boolean;
    label: string;
    hint?: string;
    disabled?: boolean;
    onchange?: (e: Event) => void;
    /** For a box the page asks about first: `preventDefault()` leaves it as it was. */
    onclick?: (e: MouseEvent) => void;
  }
  let { checked = $bindable(), label, hint, disabled = false, onchange, onclick }: Props = $props();
</script>

<label class:disabled>
  <input type="checkbox" bind:checked {disabled} {onchange} {onclick} />
  <span class="text">
    {label}
    {#if hint}<small>{hint}</small>{/if}
  </span>
</label>

<style>
  label {
    display: flex;
    align-items: flex-start;
    gap: 8px;
    color: var(--text);
    cursor: pointer;
  }
  label.disabled {
    opacity: 0.5;
    cursor: default;
  }
  input {
    appearance: none;
    flex: none;
    position: relative;
    width: 16px;
    height: 16px;
    margin: 1px 0 0;
    border: 1.5px solid var(--cb-off);
    border-radius: var(--radius-inner);
    background: transparent;
    cursor: inherit;
  }
  input:checked {
    background: var(--accent);
    border-color: var(--accent);
  }
  input:checked::after {
    content: "";
    position: absolute;
    left: 4px;
    top: 0;
    width: 4px;
    height: 8px;
    border: solid var(--on-accent);
    border-width: 0 1.5px 1.5px 0;
    transform: rotate(45deg);
  }
  input:focus-visible {
    outline: 2px solid var(--focus);
    outline-offset: 2px;
  }
  small {
    display: block;
    color: var(--muted);
    font-size: var(--text-size-sm);
  }
</style>
