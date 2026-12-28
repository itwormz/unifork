<script lang="ts">
  import { toasts } from "../lib/shell/toast.svelte";
</script>

<div class="toasts" role="status" aria-live="polite">
  {#each toasts as item (item.id)}<div class="toast">{item.text}</div>{/each}
</div>

<style>
  .toasts {
    position: fixed;
    left: 50%;
    bottom: 16px;
    transform: translateX(-50%);
    display: flex;
    flex-direction: column;
    gap: 6px;
    align-items: center;
    pointer-events: none;
    z-index: 100;
  }
  .toast {
    padding: 8px 16px;
    border-radius: var(--radius-surface);
    background: var(--seg-on);
    color: var(--text);
    box-shadow: var(--shadow-toast);
  }
</style>
