<script lang="ts">
  import type { Snippet } from "svelte";

  interface Props {
    variant?: "primary" | "secondary" | "text" | "danger";
    type?: "button" | "submit";
    disabled?: boolean;
    busy?: boolean;
    /** A button that stays on or off, such as a preset: on shows as chosen. Secondary buttons only. */
    pressed?: boolean;
    /** In a tight row the label gives way with an ellipsis; give the button a `title` with the full text. */
    shrink?: boolean;
    title?: string;
    /** What a screen reader reads when the visible label is short. */
    ariaLabel?: string;
    /** Extra classes for the caller's layout, beside the variant ones. */
    class?: string;
    onclick?: (e: MouseEvent) => void;
    children: Snippet;
  }
  let { variant = "secondary", type = "button", disabled = false, busy = false, pressed, shrink = false, title, ariaLabel, class: extra, onclick, children }: Props = $props();

  /** A busy submit button must not submit the form either. */
  function click(e: MouseEvent) {
    if (busy) e.preventDefault();
    else onclick?.(e);
  }
</script>

<!-- Busy keeps the label in place (hidden), so the width never changes. -->
<button class={[variant, shrink && "shrink", extra]} {type} {title} aria-label={ariaLabel} aria-pressed={pressed} {disabled} aria-busy={busy} aria-disabled={busy || undefined} onclick={click}>
  <span class={["label", { hidden: busy }]}>{@render children()}</span>
  {#if busy}<span class="spin" aria-hidden="true"></span>{/if}
</button>

<style>
  button {
    position: relative;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    height: 32px;
    padding: 0 16px;
    border: 0;
    border-radius: var(--radius-control);
    background: var(--seg);
    color: var(--text);
    font: inherit;
    font-weight: 500;
    cursor: pointer;
    white-space: nowrap;
  }
  button:focus-visible {
    outline: 2px solid var(--focus);
    outline-offset: 1px;
  }
  button:disabled {
    opacity: 0.5;
    cursor: default;
  }
  button[aria-busy="true"] {
    cursor: progress;
  }
  .secondary[aria-pressed="true"] {
    background: var(--seg-on);
    color: var(--accent);
  }
  .primary {
    background: var(--accent);
    color: var(--on-accent);
  }
  .text {
    background: transparent;
    color: var(--text-button);
  }
  .danger {
    background: transparent;
    color: var(--danger);
  }
  .shrink {
    min-width: 0;
    overflow: hidden;
  }
  /* An icon beside the text stays on its line. */
  .label {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    white-space: nowrap;
  }
  .shrink .label {
    display: block;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .hidden {
    visibility: hidden;
  }
  .spin {
    position: absolute;
    inset: 0;
    margin: auto;
    width: 14px;
    height: 14px;
    border: 2px solid currentColor;
    border-right-color: transparent;
    border-radius: 50%;
    animation: spin 0.8s linear infinite;
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
</style>
