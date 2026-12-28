<script lang="ts">
  import { t } from "../lib/i18n";

  let { eaten, total, onoff }: { eaten: number; total: number; onoff: () => void } = $props();
</script>

<div class="spaghetti-chip">
  <span role="status">{t("spaghetti.title")} · {t("spaghetti.count", { eaten, total })}</span>
  <button type="button" onclick={onoff}>{t("spaghetti.off")}</button>
</div>

<style>
  .spaghetti-chip {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 2px 4px 2px 12px;
    border-radius: var(--radius-full);
    border: 1px solid #f2c66d66;
    background: #f2c66d22;
    font-size: var(--text-size-sm);
  }
  button {
    border: 0;
    border-radius: var(--radius-full);
    padding: 4px 12px;
    background: var(--seg-on);
    color: var(--text);
    font: inherit;
    white-space: nowrap;
    cursor: pointer;
  }
</style>
