<script lang="ts">
  import { onMount, type Snippet } from "svelte";
  import { t } from "../lib/i18n";
  import Button from "../ui/Button.svelte";
  import Dialog from "../ui/Dialog.svelte";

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

  let body: HTMLDivElement;

  // The safe choice has the focus from the start.
  onMount(() => {
    body.querySelector("button")?.focus();
  });

  /** Tab and Shift+Tab go round the dialog's buttons only. */
  function trap(e: KeyboardEvent) {
    const buttons = [...body.querySelectorAll<HTMLButtonElement>("button:not([disabled])")];
    if (!buttons.length) return;
    const first = buttons[0];
    const last = buttons[buttons.length - 1];
    const active = document.activeElement;
    const inside = active instanceof Node && body.contains(active);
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

<Dialog label={title} {oncancel}>
  <div bind:this={body}>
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
</Dialog>

<style>
  h3 {
    margin: 0 0 8px;
    font-size: var(--text-size-lg);
  }
  ul {
    margin: 0 0 12px;
    padding-left: 20px;
    font-size: var(--text-size-md);
  }
  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
  }
</style>
