<script lang="ts">
  import { onMount, type Snippet } from "svelte";
  import { modals } from "../lib/shell/modals";
  import { dialogs } from "../lib/shell/toast.svelte";
  import Toasts from "./Toasts.svelte";

  interface Props {
    /** The accessible name: the question or the dialog's title. */
    label: string;
    children: Snippet;
    /** Escape, and a click beside a panel: the dialog stays until the owner removes it. */
    oncancel: () => void;
    /** "center": a window that asks, closed only by its buttons and Escape; "start": a panel along the left edge, a click beside it closes it too. */
    side?: "center" | "start";
    /** Where the focus goes back on closing; by default what had it at opening. Safari leaves a clicked button unfocused, so an owner opened by a click names its button. */
    opener?: HTMLElement;
  }
  let { label, children, oncancel, side = "center", opener: named }: Props = $props();

  let dialog: HTMLDialogElement;
  // Marks this dialog in the list of open ones, so its toast region knows when it is on top.
  const self = Symbol("dialog");

  // A modal dialog opens in the browser's top layer, above the drawer and any z-index,
  // and makes the page under it inert.
  onMount(() => {
    const opener = named ?? document.activeElement;
    dialog.showModal();
    modals.open++;
    dialogs.push(self);
    return () => {
      modals.open--;
      dialogs.splice(dialogs.indexOf(self), 1);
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

<!-- A click on the dialog itself, not on its content, is a click on the backdrop beside it. -->
<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
<dialog bind:this={dialog} class={side} aria-label={label} oncancel={cancel} onclick={(e) => side !== "center" && e.target === dialog && oncancel()}>
  {@render children()}
  <Toasts owner={self} />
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
  dialog.start {
    width: fit-content;
    max-width: none;
    height: 100%;
    max-height: none;
    margin: 0;
    padding: 0;
    overflow: visible;
    border: 0;
    border-radius: 0;
  }
  dialog::backdrop {
    background: var(--scrim);
  }
</style>
