<script lang="ts">
  // What a list link yields now, asked of the router's side; nothing is stored.
  // The result belongs to the link, «internal» and own DNS it was made with:
  // changing any clears it.
  import * as realApi from "../lib/server/api";
  import { addressText, checkListUrl, checkResolvers, dropReasonText } from "../lib/forms/destination";
  import { t, type Wording } from "../lib/i18n";
  import type { DropReason, Preview } from "../lib/server/types";
  import Button from "../ui/Button.svelte";

  interface Props {
    listUrl: string;
    resolversText: string;
    internal: boolean;
    locked: boolean;
    /** Addresses the router takes in one rule. */
    maxAddresses: number;
    api: Pick<typeof realApi, "previewDestination">;
    /** The link or the own DNS did not pass the check: the messages (`null` when fine). */
    onrefused: (url: string | null, dns: string | null) => void;
  }
  let { listUrl, resolversText, internal, locked, maxAddresses, api, onrefused }: Props = $props();

  const PREVIEW_SHOWN = 20;
  const REASON_SAMPLES = 5;

  let previewing = $state(false);
  let preview = $state<Preview | null>(null);
  let previewError = $state<Wording | null>(null);

  $effect(() => {
    void [listUrl, resolversText, internal];
    preview = null;
  });

  async function runPreview() {
    if (previewing) return;
    preview = null;
    previewError = null;
    const url = checkListUrl(listUrl);
    const dns = checkResolvers(resolversText);
    onrefused(url.ok ? null : url.error, dns.ok ? null : dns.error);
    if (!url.ok || !dns.ok) return;
    previewing = true;
    try {
      preview = await api.previewDestination({
        name: "preview",
        kind: "List",
        list_url: url.value,
        resolvers: dns.value,
        internal,
      });
    } catch (e) {
      previewError = () => realApi.errorText(e);
    } finally {
      previewing = false;
    }
  }

  const dropped = $derived.by(() => {
    const by = new Map<DropReason, string[]>();
    for (const d of preview?.dropped ?? []) by.set(d.reason, [...(by.get(d.reason) ?? []), d.value]);
    return [...by].map(([reason, values]) => ({ reason, values }));
  });
  const sample = (values: string[]) =>
    values.slice(0, REASON_SAMPLES).join(", ") + (values.length > REASON_SAMPLES ? ", …" : "");
</script>

<span class="hint">{t("dest.previewNote")}</span>
<Button disabled={locked} busy={previewing} onclick={runPreview}>{t("dest.preview")}</Button>
{#if previewError}<p class="error" role="alert">{previewError()}</p>{/if}
{#if preview}
  <section class="preview" data-testid="preview" aria-live="polite">
    <p>{t("dest.previewFound", { n: preview.entries.length })}</p>
    {#if preview.entries.length}
      <ul class="values">
        {#each preview.entries.slice(0, PREVIEW_SHOWN) as e, i (i)}<li>{addressText(e.value)}</li>{/each}
      </ul>
      {#if preview.entries.length > PREVIEW_SHOWN}
        <p class="hint">{t("dest.previewMore", { n: preview.entries.length - PREVIEW_SHOWN })}</p>
      {/if}
    {/if}
    {#if preview.over_limit}<p class="warn">{t("dest.previewOverLimit", { max: maxAddresses })}</p>{/if}
    {#if dropped.length}
      <p>{t("dest.previewDropped", { n: preview.dropped.length })}</p>
      <ul>
        {#each dropped as g (g.reason)}
          <li>{t("dest.previewReason", { reason: dropReasonText(g.reason), n: g.values.length, list: sample(g.values) })}</li>
        {/each}
      </ul>
    {/if}
    {#each preview.errors as message, i (i)}<p class="error">{message}</p>{/each}
  </section>
{/if}

<style>
  p {
    margin: 0;
    font-size: var(--text-size-base);
  }
  .warn {
    color: var(--warning);
  }
  .hint {
    color: var(--muted);
    font-size: var(--text-size-sm);
  }
  .error {
    color: var(--danger);
  }
  .preview {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 8px 12px;
    border: 1px solid var(--line);
    border-radius: var(--radius-control);
  }
  ul {
    margin: 0;
    padding-left: 20px;
    font-size: var(--text-size-base);
    overflow-wrap: anywhere;
  }
  .values {
    font-family: ui-monospace, monospace;
    font-variant-numeric: tabular-nums;
  }
</style>
