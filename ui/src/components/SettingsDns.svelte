<script lang="ts">
  import { untrack } from "svelte";
  import * as realApi from "../lib/server/api";
  import { addressText, checkDomain } from "../lib/forms/destination";
  import { trackDirty } from "../lib/shell/guard.svelte";
  import { isKey, t, type Wording } from "../lib/i18n";
  import { checkResolvers, serverSettingsError } from "../lib/forms/settings";
  import { toast } from "../lib/shell/toast.svelte";
  import type { Preview, RefreshSettings } from "../lib/server/types";
  import Button from "../ui/Button.svelte";
  import Field from "../ui/Field.svelte";
  import Input from "../ui/Input.svelte";
  import Section from "../ui/Section.svelte";
  import Textarea from "../ui/Textarea.svelte";
  import SectionFooter from "./SectionFooter.svelte";

  interface Props {
    settings: RefreshSettings;
    api: Pick<typeof realApi, "previewDestination">;
    onsave: (next: RefreshSettings) => Promise<void>;
  }
  let { settings, api, onsave }: Props = $props();

  const stored = $derived(settings.resolvers.join("\n"));
  let text = $state(untrack(() => settings.resolvers.join("\n")));
  let resolverError = $state<Wording | null>(null);
  let error = $state<Wording | null>(null);
  let saving = $state(false);

  trackDirty(() => text !== stored);

  function cancel() {
    text = stored;
    resolverError = null;
    error = null;
  }

  async function save() {
    if (saving) return;
    error = null;
    const checked = checkResolvers(text);
    // Checked again when shown, so the message follows a language switch.
    const typed = text;
    resolverError = checked.ok
      ? null
      : () => {
          const again = checkResolvers(typed);
          return again.ok ? "" : again.error;
        };
    if (!checked.ok) return;
    saving = true;
    try {
      await onsave({ ...settings, resolvers: checked.value });
      text = stored;
      toast(t("settings.saved"));
    } catch (e) {
      const known = serverSettingsError(e);
      if (known?.field === "resolvers") resolverError = () => t(known.key);
      else error = known ? () => t(known.key) : () => realApi.errorText(e);
    } finally {
      saving = false;
    }
  }

  // Domain check: a preview of a temporary destination; nothing is created or stored.
  let domain = $state("");
  let domainError = $state<string | null>(null);
  let checking = $state(false);
  let found = $state<Preview | null>(null);
  let checkError = $state<Wording | null>(null);

  async function check() {
    if (checking) return;
    found = null;
    checkError = null;
    const checked = checkDomain(domain);
    domainError = checked.ok ? null : checked.error;
    if (!checked.ok) return;
    checking = true;
    try {
      found = await api.previewDestination({ name: "check", kind: "Domains", domains: [checked.value] });
    } catch (e) {
      checkError = () => realApi.errorText(e);
    } finally {
      checking = false;
    }
  }

  const reason = (r: string) => {
    const key = `drop.${r}`;
    return isKey(key) ? t(key) : r;
  };
</script>

<Section>
  <Field label={t("dns.resolvers")} hint={t("dns.resolversHint")} error={resolverError?.() ?? null}>
    {#snippet children(id)}
      <Textarea {id} rows={3} spellcheck={false} bind:value={text} disabled={saving} invalid={!!resolverError} />
    {/snippet}
  </Field>
  <SectionFooter {saving} error={error?.() ?? null} onsave={save} oncancel={cancel} />
</Section>

<Section title={t("dns.checkTitle")}>
  <Field label={t("dns.domain")} hint={t("dns.checkNote")} error={domainError}>
    {#snippet children(id)}
      <Input {id} spellcheck={false} bind:value={domain} disabled={checking} placeholder="example.com" invalid={!!domainError} />
    {/snippet}
  </Field>
  <div class="check">
    <Button busy={checking} onclick={check}>{t("dns.check")}</Button>
  </div>
  {#if checkError}<p class="error" role="alert">{checkError()}</p>{/if}
  {#if found}
    <div aria-live="polite" class="found">
      {#if found.entries.length}
        <h4>{t("dns.found", { n: found.entries.length })}</h4>
        <ul>
          {#each found.entries as entry (addressText(entry.value))}
            <li>{addressText(entry.value)}</li>
          {/each}
        </ul>
      {:else}
        <p>{t("dns.none")}</p>
      {/if}
      {#if found.over_limit}<p class="warn">{t("dns.overLimit")}</p>{/if}
      {#if found.dropped.length}
        <h4>{t("dns.dropped", { n: found.dropped.length })}</h4>
        <ul>
          {#each found.dropped as drop, i (i)}
            <li>{t("dns.droppedItem", { value: drop.value, reason: reason(drop.reason) })}</li>
          {/each}
        </ul>
      {/if}
      {#each found.errors as message, i (i)}<p class="error">{message}</p>{/each}
    </div>
  {/if}
</Section>

<style>
  .found {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  h4 {
    margin: 4px 0 0;
    font-size: var(--text-size-base);
    font-weight: 600;
  }
  ul {
    margin: 0;
    padding-left: 20px;
    overflow-wrap: anywhere;
  }
  p {
    margin: 0;
  }
  .warn {
    color: var(--warning);
  }
  .error {
    color: var(--danger);
  }
</style>
