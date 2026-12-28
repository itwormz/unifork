<script lang="ts">
  // The addresses a dynamic destination yields: «refresh now», its stored
  // versions, and making one of them current (confirm a held one, roll back
  // to a previous one) with the per-item result as after «Apply».
  import { untrack } from "svelte";
  import * as realApi from "../lib/server/api";
  import { acceptErrorText, addressText, versionStatusText } from "../lib/forms/destination";
  import { lang, plural, t, words, type Wording } from "../lib/i18n";
  import { reasonText, resultTitle } from "../lib/model/queue";
  import type { ApplyItemView, Freshness, Model, RefreshView, VersionDetail, VersionSummary } from "../lib/server/types";
  import Button from "../ui/Button.svelte";
  import Skeleton from "../ui/Skeleton.svelte";
  import Confirm from "./Confirm.svelte";
  import ItemResult from "./ItemResult.svelte";

  interface Props {
    model: Model;
    destinationId: number;
    freshness: Freshness | null;
    api: Pick<typeof realApi, "refreshDestination" | "destinationVersions" | "destinationVersion" | "acceptVersion">;
    /** A request is running; shared with the editor around. */
    busy: boolean;
    /** The destination cannot be changed now (marked for deletion, read-only). */
    locked: boolean;
    /** Something changed on the server: re-read the model. */
    onchanged: () => Promise<boolean> | void;
    /** The version Confirm is up: the editor around holds its panel, so Escape closes only the Confirm. */
    confirming?: boolean;
  }
  let {
    model,
    destinationId,
    freshness,
    api,
    busy = $bindable(),
    locked,
    onchanged,
    confirming = $bindable(false),
  }: Props = $props();
  const off = $derived(busy || locked);

  const stamp = (seconds: number) => new Date(seconds * 1000).toLocaleString(lang.current);
  const addresses = (n: number) => t("ver.count", { n, word: plural(n, words.address) });

  let versions = $state<VersionSummary[] | null>(null);
  let loadError = $state<Wording | null>(null);
  /** The current version's size (U-R8); `null` until the versions are read. */
  const count = $derived(versions ? (versions.find((v) => v.status === "Current")?.count ?? 0) : null);

  async function load() {
    try {
      versions = await api.destinationVersions(destinationId);
      loadError = null;
    } catch (e) {
      loadError = () => realApi.errorText(e);
    }
  }
  $effect(() => {
    void destinationId;
    untrack(() => void load());
  });

  function outcomeText(r: RefreshView): string {
    switch (r.outcome) {
      case "unchanged":
        return t("dest.outcome.unchanged");
      case "new_current":
        return t("dest.outcome.newCurrent");
      case "held":
        return t("dest.outcome.held", { reason: r.reason ? reasonText(r.reason, r.codes) : t("dest.noReason") });
      case "failed":
        return t("dest.outcome.failed", { reason: r.reason ?? t("dest.noReason") });
      default:
        return t("dest.outcome.other");
    }
  }

  let refreshResult = $state<RefreshView | null>(null);
  let refreshError = $state<Wording | null>(null);
  async function refreshNow() {
    if (off) return;
    busy = true;
    refreshResult = null;
    refreshError = null;
    try {
      refreshResult = await api.refreshDestination(destinationId);
      await onchanged();
      await load();
    } catch (e) {
      refreshError = () => realApi.errorText(e);
    } finally {
      busy = false;
    }
  }

  /** The version shown with its addresses, and what was read for each one: entries or an error. */
  let open = $state<number | null>(null);
  let details = $state<Record<number, VersionDetail | { error: Wording }>>({});
  async function toggle(v: VersionSummary) {
    open = open === v.id ? null : v.id;
    if (open === null || (details[v.id] && !("error" in details[v.id]))) return;
    try {
      details[v.id] = await api.destinationVersion(destinationId, v.id);
    } catch (e) {
      details[v.id] = { error: () => realApi.errorText(e) };
    }
  }

  /** The version waiting for the operator's go-ahead in the Confirm. */
  let asking = $state<VersionSummary | null>(null);
  $effect(() => {
    confirming = asking !== null;
  });
  const ask = (v: VersionSummary) => {
    if (!off) asking = v;
  };
  let results = $state<ApplyItemView[] | null>(null);
  let acceptError = $state<Wording | null>(null);
  async function accept() {
    const version = asking;
    asking = null;
    if (!version || off) return;
    busy = true;
    results = null;
    acceptError = null;
    try {
      results = await api.acceptVersion(destinationId, version.id);
    } catch (e) {
      acceptError = () => acceptErrorText(e);
    }
    // A sync can fail after the version was made current: re-read either way.
    try {
      await onchanged();
      await load();
    } finally {
      busy = false;
    }
  }
</script>

<section data-testid="addresses">
  <h3>{t("dest.addresses")}</h3>
  {#if loadError}
    <p class="error" role="alert">{t("ver.loadFailed", { error: loadError() })}</p>
  {:else}
    <p>{t("dest.found", { n: count ?? "…" })}</p>
  {/if}
  <p>{t("dest.lastUpdate", { when: freshness?.last_success ? stamp(freshness.last_success) : t("dest.never") })}</p>
  {#if freshness?.last_error}<p class="error">{t("dest.lastError", { error: freshness.last_error })}</p>{/if}
  <Button disabled={off} onclick={refreshNow}>{t("dest.refreshNow")}</Button>
  {#if refreshResult}<p data-testid="refresh-result">{outcomeText(refreshResult)}</p>{/if}
  {#if refreshError}<p class="error" role="alert" data-testid="refresh-error">{refreshError()}</p>{/if}

  <h3>{t("ver.title")}</h3>
  {#if versions === null}
    {#if !loadError}<Skeleton rows={2} height={40} label={t("ver.loading")} />{/if}
  {:else if versions.length === 0}
    <p class="hint">{t("ver.none")}</p>
  {:else}
    <ul class="versions" data-testid="versions">
      {#each versions as v (v.id)}
        {@const detail = details[v.id]}
        <li class:held={typeof v.status === "object"}>
          <div class="row">
            <button type="button" class="link" aria-expanded={open === v.id} onclick={() => toggle(v)}>
              {stamp(v.created_at)} · {versionStatusText(v.status)} · {addresses(v.count)} ·
              {t("ver.diff", { added: v.added, removed: v.removed })}
            </button>
            {#if v.status === "Previous"}
              <Button disabled={off} onclick={() => ask(v)}>{t("ver.rollback")}</Button>
            {:else if v.status !== "Current"}
              <Button disabled={off} onclick={() => ask(v)}>{t("ver.accept")}</Button>
            {/if}
          </div>
          {#if open === v.id}
            {#if !detail}
              <!-- One 17 px line per address, as the list will be (it scrolls past 240 px). -->
              <Skeleton rows={Math.min(v.count, 14)} height={17} gap={0} label={t("ver.entriesLoading")} />
            {:else if "error" in detail}
              <p class="error">{t("ver.entriesFailed", { error: detail.error() })}</p>
            {:else if detail.entries.length === 0}
              <p class="hint">{t("ver.empty")}</p>
            {:else}
              <div class="values">
                {#each detail.entries as e, i (i)}<span>{addressText(e.value)}</span>{/each}
              </div>
            {/if}
          {/if}
        </li>
      {/each}
    </ul>
  {/if}

  {#if results}
    <div class="results" data-testid="accept-result" aria-live="polite">
      {#each results as r (r.id)}
        <div class="item">
          <span>{resultTitle(r.id, model)}</span>
          <ItemResult item={r} />
        </div>
      {:else}
        <p>{t("ver.noRules")}</p>
      {/each}
    </div>
  {/if}
  {#if acceptError}<p class="error" role="alert" data-testid="accept-error">{acceptError()}</p>{/if}
</section>

{#if asking}
  {@const held = asking.status !== "Previous"}
  <Confirm
    title={t(held ? "ver.acceptTitle" : "ver.rollbackTitle", { when: stamp(asking.created_at) })}
    lines={[t("ver.becomesCurrent", { n: asking.count, word: plural(asking.count, words.address) }), t("ver.rulesSync"), t("ver.draftNote")]}
    confirmLabel={held ? t("ver.accept") : t("ver.rollbackConfirm")}
    onconfirm={accept}
    oncancel={() => (asking = null)}
  />
{/if}

<style>
  section {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  h3 {
    margin: 0;
    font-size: var(--text-size-md);
  }
  p {
    margin: 0;
    font-size: var(--text-size-md);
  }
  .hint {
    font-size: var(--text-size-base);
    color: var(--muted);
  }
  .error {
    color: var(--danger);
  }
  ul {
    display: flex;
    flex-direction: column;
    gap: 6px;
    margin: 0;
    padding: 0;
    list-style: none;
  }
  li {
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding: 6px 8px;
    border: 1px solid var(--line);
    border-radius: var(--radius-item);
    font-size: var(--text-size-base);
  }
  li.held {
    border-color: var(--warning);
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }
  .values {
    display: flex;
    flex-direction: column;
    max-height: 240px;
    overflow-y: auto;
    scrollbar-gutter: stable;
    font-family: ui-monospace, monospace;
    font-size: var(--text-size-sm);
    overflow-wrap: anywhere;
  }
  .results {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .item {
    display: flex;
    flex-direction: column;
    gap: 2px;
    font-size: var(--text-size-base);
    overflow-wrap: anywhere;
  }
  button.link {
    flex: 1;
    color: inherit;
    font: inherit;
    cursor: pointer;
    min-width: 0;
    background: none;
    border: none;
    padding: 0;
    text-align: left;
    overflow-wrap: anywhere;
  }
</style>
