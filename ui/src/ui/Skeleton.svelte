<script lang="ts">
  // A placeholder with the size of what is loading: rows of one height, so the content does not push anything when it arrives.
  interface Props {
    rows?: number;
    /** Height of one row in px: that of the real row. */
    height: number;
    /** Space between rows in px: that of the list it stands in for. */
    gap?: number;
    /** The loading text: kept for a screen reader. */
    label: string;
  }
  let { rows = 1, height, gap = 8, label }: Props = $props();
</script>

<div class="skeleton" role="status" aria-busy="true" style:gap="{gap}px">
  {#each { length: Math.max(1, rows) } as _, i (i)}<div class="block" style:height="{height}px"></div>{/each}
  <span class="sr">{label}</span>
</div>

<style>
  .skeleton {
    display: flex;
    flex-direction: column;
  }
  .block {
    border-radius: var(--radius-control);
    background: var(--field);
    animation: pulse 1.4s ease-in-out infinite;
  }
  .sr {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
  @keyframes pulse {
    50% {
      opacity: 0.55;
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .block {
      animation: none;
    }
  }
</style>
