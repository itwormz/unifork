<script lang="ts">
  import { onMount, type Snippet } from "svelte";
  import { modals } from "../lib/shell/modals";

  interface Props {
    /** The accessible name: the question or the dialog's title. */
    label: string;
    children: Snippet;
    /** Escape: the dialog stays until the owner removes it. */
    oncancel: () => void;
  }
  let { label, children, oncancel }: Props = $props();

  let dialog: HTMLDialogElement;

  // A modal dialog opens in the browser's top layer, above the drawer and any z-index,
  // and makes the page under it inert.
  onMount(() => {
    const opener = document.activeElement;
    dialog.showModal();
    modals.open++;
    return () => {
      modals.open--;
      // The dialog is already out of the page when this runs, so the browser has dropped
      // the focus to <body> instead of giving it back: the opener gets it, HTML or SVG.
      dialog.close();
      const lost = !document.activeElement || document.activeElement === document.body;
      if (lost && (opener instanceof HTMLElement || opener instanceof SVGElement) && opener.isConnected) opener.focus();
    };
  });

  function cancel(e: Event) {
    e.preventDefault();
    oncancel();
  }
</script>

<dialog bind:this={dialog} aria-label={label} oncancel={cancel}>
  {@render children()}
</dialog>

<style>
  dialog {
    width: min(420px, calc(100% - 32px));
    max-height: calc(100% - 32px);
    margin: auto;
    padding: 16px;
    overflow-y: auto;
    scrollbar-gutter: stable;
    border: 1px solid var(--line);
    border-radius: var(--radius-surface);
    background: var(--card);
    color: var(--text);
  }
  dialog::backdrop {
    background: var(--scrim);
  }
</style>
