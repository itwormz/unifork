<script lang="ts">
  import type { Snippet } from "svelte";

  /** What names the box: words beside it, the same words for a screen reader only, or richer content beside it. */
  type Name =
    | { label: string; hint?: string; hideLabel?: false; children?: never }
    /** The row around the box already says what it is for: the box stands alone, still big enough to tap. */
    | { label: string; hideLabel: true; hint?: never; children?: never }
    | { children: Snippet; label?: never; hint?: never; hideLabel?: never };
  type Props = Name & {
    checked: boolean;
    disabled?: boolean;
    onchange?: (e: Event) => void;
    /** For a box the page asks about first: `preventDefault()` leaves it as it was. */
    onclick?: (e: MouseEvent) => void;
  }
  let { checked = $bindable(), label, hint, hideLabel = false, children, disabled = false, onchange, onclick }: Props = $props();
</script>

<label class={{ bare: hideLabel }}>
  <input type="checkbox" aria-label={hideLabel ? label : undefined} bind:checked {disabled} {onchange} {onclick} />
  {#if children}
    <span class="text">{@render children()}</span>
  {:else if !hideLabel}
    <span class="text">
      {label}
      {#if hint}<small>{hint}</small>{/if}
    </span>
  {/if}
</label>

<style>
  /* At least 24 px to tap. The box and the first line of the words are centred in the first 24 px, so a box stays by the first line when the words wrap or a hint follows. */
  label {
    display: flex;
    align-items: flex-start;
    gap: 8px;
    min-height: 24px;
    color: var(--text);
    cursor: pointer;
  }
  /* Disabled by its own flag or by a fieldset around it. */
  label:has(input:disabled) {
    opacity: 0.5;
    cursor: default;
  }
  .bare {
    flex: none;
    align-items: center;
    justify-content: center;
    min-width: 24px;
  }
  .text {
    min-width: 0;
    /* 4 px where a browser has no lh unit. */
    padding-block: 4px;
    padding-block: calc((24px - 1lh) / 2);
  }
  .bare input {
    margin: 0;
  }
  input {
    appearance: none;
    flex: none;
    position: relative;
    width: 16px;
    height: 16px;
    margin: 4px 0 0;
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
