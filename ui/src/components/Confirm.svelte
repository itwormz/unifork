<script lang="ts">
  import { onMount, type Snippet } from "svelte";
  import { t } from "../lib/i18n";
  import { modals } from "../lib/shell/modals";
  import Button from "../ui/Button.svelte";

  interface Props {
    title: string;
    /** What happens, one line each. */
    lines?: string[];
    children?: Snippet;
    confirmLabel: string;
    /** The safe button; "Cancel" unless the question needs other words. */
    cancelLabel?: string;
    onconfirm: () => void;
    oncancel: () => void;
  }
  let { title, lines = [], children, confirmLabel, cancelLabel, onconfirm, oncancel }: Props = $props();

  let dialog: HTMLDivElement;

  // The safe choice has the focus from the start.
  onMount(() => {
    dialog.querySelector("button")?.focus();
    modals.open++;
    return () => modals.open--;
  });

  /** Tab and Shift+Tab go round the dialog's buttons only. */
  function trap(e: KeyboardEvent) {
    const buttons = [...dialog.querySelectorAll<HTMLButtonElement>("button:not([disabled])")];
    if (!buttons.length) return;
    const first = buttons[0];
    const last = buttons[buttons.length - 1];
    const active = document.activeElement;
    const inside = active instanceof Node && dialog.contains(active);
    if (!inside || (e.shiftKey && active === first) || (!e.shiftKey && active === last)) {
      e.preventDefault();
      (e.shiftKey ? last : first).focus();
    }
  }

  function onkeydown(e: KeyboardEvent) {
    if (e.key === "Tab") return trap(e);
    if (e.key !== "Escape" || e.defaultPrevented) return;
    // Escape closes only the dialog, never the panel under it (held meanwhile).
    e.preventDefault();
    oncancel();
  }
</script>

<svelte:window onkeydowncapture={onkeydown} />

<div class="backdrop">
  <div class="dialog" role="dialog" aria-modal="true" aria-label={title} bind:this={dialog}>
    <h3>{title}</h3>
    {#if lines.length}
      <ul>
        {#each lines as line}<li>{line}</li>{/each}
      </ul>
    {/if}
    {@render children?.()}
    <div class="actions">
      <Button variant="text" onclick={oncancel}>{cancelLabel ?? t("common.cancel")}</Button>
      <Button variant="primary" onclick={onconfirm}>{confirmLabel}</Button>
    </div>
  </div>
</div>

<style>
  .backdrop {
    position: fixed;
    inset: 0;
    z-index: 20;
    display: grid;
    place-items: center;
    padding: 16px;
    background: rgb(0 0 0 / 0.5);
  }
  .dialog {
    width: min(420px, 100%);
    max-height: 100%;
    overflow-y: auto;
    scrollbar-gutter: stable;
    padding: 16px;
    background: var(--card);
    border: 1px solid var(--line);
    border-radius: var(--radius);
  }
  h3 {
    margin: 0 0 8px;
    font-size: 16px;
  }
  ul {
    margin: 0 0 12px;
    padding-left: 18px;
    font-size: 14px;
  }
  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
  }
</style>
