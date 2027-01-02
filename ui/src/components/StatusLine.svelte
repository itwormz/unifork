<script lang="ts">
  import { t } from "../lib/i18n";
  import type { Model } from "../lib/server/types";

  let { model }: { model: Model } = $props();

  const stale = $derived(
    model.destinations.filter((d) => d.freshness?.stale || d.freshness?.last_error).length,
  );
</script>

<footer>
  <span class={{ warn: stale > 0 }}>{t("status.stale", { n: stale })}</span>
  <span>{t("status.storage", { state: model.persistent ? t("status.volume") : t("status.noVolume") })}</span>
</footer>

<style>
  footer {
    display: flex;
    flex-wrap: wrap;
    gap: 4px 20px;
    padding: 8px 16px;
    border-top: 1px solid var(--line);
    font-size: var(--text-size-base);
    color: var(--muted);
  }
  .warn {
    color: var(--warning);
  }
</style>
