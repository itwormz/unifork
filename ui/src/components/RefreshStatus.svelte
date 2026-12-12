<script lang="ts">
  import { onMount } from "svelte";
  import { errorText } from "../lib/server/api";
  import { lang, t, type Wording } from "../lib/i18n";
  import type { RefreshSummary } from "../lib/server/types";
  import Button from "../ui/Button.svelte";
  import Section from "../ui/Section.svelte";

  interface Props {
    readStatus: () => Promise<RefreshSummary>;
    runRefresh: () => Promise<RefreshSummary>;
  }
  let { readStatus, runRefresh }: Props = $props();

  let summary = $state<RefreshSummary | null>(null);
  const failures = $derived(summary ? Object.entries(summary.errors) : []);
  let error = $state<Wording | null>(null);
  let refreshing = $state(false);
  let generation = 0;

  onMount(() => {
    let stopped = false;
    async function read() {
      if (refreshing) return;
      const request = ++generation;
      try {
        const status = await readStatus();
        if (!stopped && request === generation) {
          summary = status;
          error = null;
        }
      } catch (e) {
        if (!stopped && request === generation) error = () => errorText(e);
      }
    }
    void read();
    const timer = setInterval(read, 30_000);
    return () => {
      stopped = true;
      clearInterval(timer);
    };
  });

  async function refreshNow() {
    generation++;
    refreshing = true;
    error = null;
    try {
      summary = await runRefresh();
    } catch (e) {
      error = () => errorText(e);
    } finally {
      refreshing = false;
    }
  }

  const stamp = (seconds: number) => new Date(seconds * 1000).toLocaleString(lang.current);
  const nextTime = (seconds: number) => seconds * 1000 <= Date.now() ? t("refresh.due") : stamp(seconds);
</script>

<Section>
  <div class="status">
    <div role="status">
      {#if summary}
        {t("refresh.last", { time: summary.last_success === null ? t("dest.never") : stamp(summary.last_success) })}
        · {t("refresh.next", { time: summary.next_due === null ? t("refresh.none") : nextTime(summary.next_due) })}
        {#if !failures.length} · {t("refresh.noErrors")}{/if}
      {:else if !error}
        {t("settings.loading")}
      {/if}
    </div>
    <Button busy={refreshing} onclick={refreshNow}>{t("dest.refreshNow")}</Button>
  </div>
  {#if error}<p class="error" role="alert">{error()}</p>{/if}
  {#if failures.length}
    <ul class="error" aria-label={t("refresh.errors")}>
      {#each failures as [id, message] (id)}
        <li>{t("refresh.failure", { id, message })}</li>
      {/each}
    </ul>
  {/if}
</Section>

<style>
  .status { display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between; gap: 8px; }
  .error { margin: 0; color: var(--danger); overflow-wrap: anywhere; }
</style>
