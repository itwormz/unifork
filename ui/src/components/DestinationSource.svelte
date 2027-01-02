<script lang="ts">
  // Where a destination's addresses come from, by kind: typed values, a list
  // link, stored entries, «internal» and own DNS.
  import * as realApi from "../lib/server/api";
  import { addressText, isDynamic, type Field as FieldName } from "../lib/forms/destination";
  import { t } from "../lib/i18n";
  import type { AddressEntry, DestinationKind } from "../lib/server/types";
  import Button from "../ui/Button.svelte";
  import Checkbox from "../ui/Checkbox.svelte";
  import Field from "../ui/Field.svelte";
  import Input from "../ui/Input.svelte";
  import Textarea from "../ui/Textarea.svelte";

  interface Props {
    kind: DestinationKind;
    locked: boolean;
    /** Errors to show, by field. */
    shown: Partial<Record<FieldName, string>>;
    /** Stored entries listed with «remove». */
    listed: AddressEntry[];
    needsAck: boolean;
    api: Pick<typeof realApi, "previewDestination">;
    understood: boolean;
    domainsText: string;
    addressesText: string;
    listUrl: string;
    resolversText: string;
    internal: boolean;
    removed: string[];
    /** The errors the list link and own DNS got when a preview was asked (the preview section sets them); typing clears them. */
    urlError?: string | null;
    dnsError?: string | null;
    /** A change that is not typing (a remove or restore click). */
    ondirty: () => void;
  }
  let {
    kind,
    locked,
    shown,
    listed,
    needsAck,
    api,
    understood = $bindable(),
    domainsText = $bindable(),
    addressesText = $bindable(),
    listUrl = $bindable(),
    resolversText = $bindable(),
    internal = $bindable(),
    removed = $bindable(),
    urlError = $bindable(null),
    dnsError = $bindable(null),
    ondirty,
  }: Props = $props();

  const urlShown = $derived(shown.listUrl ?? urlError);
  const dnsShown = $derived(shown.resolvers ?? dnsError);
  const valuesLabel = $derived(kind === "Addresses" ? t("dest.valuesAddresses") : t("dest.valuesDomains"));

  function toggle(text: string) {
    removed = removed.includes(text) ? removed.filter((r) => r !== text) : [...removed, text];
    ondirty();
  }
</script>

{#if kind === "Everything"}
  <p class="warn">{t("dest.everythingWarn")}</p>
  {#if needsAck}
    <Checkbox bind:checked={understood} label={t("dest.everythingAck")} disabled={locked} />
  {/if}
{:else if kind === "List"}
  <Field label={t("dest.listUrl")} error={urlShown}>
    {#snippet children(id)}
      <Input {id} bind:value={listUrl} disabled={locked} placeholder="https://" spellcheck={false} invalid={!!urlShown} oninput={() => (urlError = null)} />
    {/snippet}
  </Field>
{:else}
  <Field label={t("dest.values")} error={shown.values}>
    {#snippet children(id)}
      {#if kind === "Addresses"}
        <Textarea {id} rows={5} bind:value={addressesText} disabled={locked} invalid={!!shown.values} />
      {:else}
        <Textarea {id} rows={5} bind:value={domainsText} disabled={locked} invalid={!!shown.values} />
      {/if}
      <span class="hint">{valuesLabel}</span>
    {/snippet}
  </Field>
{/if}

{#if listed.length}
  <div class="stored">
    <span class="caption">{t("dest.stored")}</span>
    {#each listed as a (addressText(a.value))}
      {const text = $derived(addressText(a.value))}
      <div class={["row", { gone: removed.includes(text) }]}>
        <span>{text} <em>{a.origin === "Manual" ? t("dest.manual") : t("dest.imported")}</em></span>
        <Button disabled={locked} onclick={() => toggle(text)}>
          {removed.includes(text) ? t("common.restore") : t("common.remove")}
        </Button>
      </div>
    {/each}
  </div>
{/if}

{#if isDynamic(kind)}
  <Checkbox bind:checked={internal} label={kind === "List" ? t("dest.internalList") : t("dest.internal")} disabled={locked} />
  <Field label={t("dest.ownDns")} error={dnsShown}>
    {#snippet children(id)}
      <Textarea {id} rows={2} bind:value={resolversText} disabled={locked} spellcheck={false} invalid={!!dnsShown} oninput={() => (dnsError = null)} />
      <span class="hint">{t("dest.ownDnsHint")}</span>
    {/snippet}
  </Field>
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
  em {
    font-size: var(--text-size-sm);
    font-style: normal;
    color: var(--muted);
  }
  .stored {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .caption {
    color: var(--muted);
    font-size: var(--text-size-sm);
  }
  .row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    font-size: var(--text-size-base);
    overflow-wrap: anywhere;
  }
  .gone span {
    text-decoration: line-through;
    opacity: 0.6;
  }
</style>
