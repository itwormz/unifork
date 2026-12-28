<script lang="ts">
  // One item's outcome of a write to the router, the same after «Apply» and
  // after a version made current.
  import { reasonText, resultText } from "../lib/model/queue";
  import type { ApplyItemView } from "../lib/server/types";

  let { item }: { item: ApplyItemView } = $props();
</script>

<div class="result {item.result}">
  <strong>{resultText(item.result)}</strong>
  {#if item.reason}<span>{reasonText(item.reason, item.codes)}</span>{/if}
</div>

<style>
  .result {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    font-size: var(--text-size-base);
  }
  .result.applied {
    color: var(--ok);
  }
  .result.conflict,
  .result.skipped {
    color: var(--warning);
  }
  .result.failed {
    color: var(--danger);
  }
</style>
