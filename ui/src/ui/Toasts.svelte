<script lang="ts">
  import { dialogs, toasts } from "../lib/shell/toast.svelte";

  interface Props {
    /** The dialog this region sits in; none on the page. Only the region of the top dialog, or of the page when none is open, shows toasts. */
    owner?: symbol;
  }
  let { owner }: Props = $props();

  let region: HTMLDivElement;
  let open = false;
  const top = $derived(owner ? dialogs.at(-1) === owner : dialogs.length === 0);
  const shown = $derived(top ? toasts : []);

  // The region opens once and stays open, empty and see-through, so screen readers know the live
  // region before a message arrives. A layer's region opens when the layer is up, to lie above it,
  // and closes when it goes, to open above it again next time.
  $effect(() => {
    const up = !owner || dialogs.includes(owner);
    if (up === open) return;
    if (up) region.showPopover();
    else region.hidePopover();
    open = up;
  });
</script>

<div class="toasts" role="status" aria-live="polite" popover="manual" bind:this={region}>
  {#each shown as item (item.id)}<div class="toast">{item.text}</div>{/each}
</div>

<style>
  .toasts {
    /* At the top, under the top bar: the bottom of a form holds its buttons, and on a phone the drawer's Save. */
    inset: calc(var(--top-bar-height, 0px) + 8px) 0 auto;
    width: fit-content;
    max-width: calc(100% - 32px);
    margin: 0 auto;
    padding: 0;
    border: 0;
    background: none;
    overflow: visible;
    flex-direction: column;
    gap: 6px;
    align-items: center;
    pointer-events: none;
  }
  .toasts:popover-open {
    display: flex;
  }
  .toast {
    padding: 8px 16px;
    border-radius: var(--radius-surface);
    background: var(--seg-on);
    color: var(--text);
    box-shadow: var(--shadow-toast);
  }
</style>
