<script lang="ts">
  import { untrack } from "svelte";
  import { errorText, type addressRefreshStatus, type refreshAddressesNow } from "../lib/server/api";
  import { trackDirty } from "../lib/shell/guard.svelte";
  import { lang, t, type Key, type Wording } from "../lib/i18n";
  import {
    checkRefresh,
    formOf,
    presetForm,
    refreshHints,
    refreshPreset,
    refreshPresets,
    serverSettingsError,
    type Errors,
    type RefreshForm,
    type SettingsField,
  } from "../lib/forms/settings";
  import { toast } from "../lib/shell/toast.svelte";
  import type { RefreshSettings } from "../lib/server/types";
  import Button from "../ui/Button.svelte";
  import RefreshStatus from "./RefreshStatus.svelte";
  import Input from "../ui/Input.svelte";
  import Section from "../ui/Section.svelte";
  import SectionFooter from "./SectionFooter.svelte";

  interface Props {
    settings: RefreshSettings;
    api: { addressRefreshStatus: typeof addressRefreshStatus; refreshAddressesNow: typeof refreshAddressesNow };
    onsave: (next: RefreshSettings) => Promise<void>;
  }
  let { settings, api, onsave }: Props = $props();
  const uid = $props.id();

  let form = $state<RefreshForm>(formOf(untrack(() => settings)));
  const initial = $derived(formOf(settings));
  const dirty = $derived(Object.keys(initial).some((key) => form[key as keyof RefreshForm] !== initial[key as keyof RefreshForm]));
  const preset = $derived(refreshPreset(settings, form));
  const hints = $derived(refreshHints(form));
  const prefixCount = $derived(hints.ipv4Count === null ? "" : Intl.NumberFormat(lang.current, {
    notation: "compact", maximumFractionDigits: 1,
  }).format(hints.ipv4Count));
  trackDirty(() => dirty);

  let errors = $state<Errors>({});
  let error = $state<Wording | null>(null);
  let saving = $state(false);

  function replaceForm(next: RefreshForm) {
    form = next;
    errors = {};
    error = null;
  }

  function duration(seconds: number): string {
    return ([["hour", 3600], ["minute", 60], ["second", 1]] as const)
      .map(([unit, step], i) => {
        const value = i === 0 ? Math.floor(seconds / step) : Math.floor(seconds / step) % 60;
        return value || (seconds === 0 && unit === "minute")
          ? Intl.NumberFormat(lang.current, { style: "unit", unit, unitDisplay: "short" }).format(value)
          : "";
      })
      .filter(Boolean)
      .join(" ");
  }

  async function save() {
    if (saving) return;
    error = null;
    const checked = checkRefresh(settings, form);
    errors = checked.ok ? {} : checked.errors;
    if (!checked.ok) return;
    saving = true;
    try {
      await onsave(checked.value);
      form = formOf(settings);
      toast(t("settings.saved"));
    } catch (e) {
      const known = serverSettingsError(e);
      if (known && known.field !== "resolvers") errors = { [known.field]: known.key };
      else error = known ? () => t(known.key) : () => errorText(e);
    } finally {
      saving = false;
    }
  }
</script>

{#snippet number(key: keyof RefreshForm, group: SettingsField, label: Key)}
  <span class="number">
    <label class="sr-only" for={`${uid}-${key}`}>{t(label)}</label>
    <Input id={`${uid}-${key}`} inputmode="decimal" bind:value={form[key]} disabled={saving} invalid={!!errors[group]} />
  </span>
{/snippet}

{#snippet fieldError(key: SettingsField)}
  {@const message = errors[key]}
  {#if message}<p class="error" role="alert">{t(message)}</p>{/if}
{/snippet}

<RefreshStatus readStatus={api.addressRefreshStatus} runRefresh={api.refreshAddressesNow} />
<Section title={t("refresh.frequency")}>
  <div class="presets" role="group" aria-label={t("refresh.presets")}>
    {#each refreshPresets as name (name)}
      <button type="button" aria-pressed={preset === name} disabled={saving} onclick={() => replaceForm(presetForm(name))}>
        {t(`refresh.preset.${name}`)}
      </button>
    {/each}
    <span class:active={preset === "custom"} class="custom" aria-current={preset === "custom" ? "true" : undefined}>{t("refresh.preset.custom")}</span>
  </div>
  <div class="setting">
    <strong>{t("refresh.domains")}</strong>
    <div class="sentence">
      {t("refresh.atMost")} {@render number("ttlMin", "ttl", "refresh.ttlMin")} {t("refresh.minutes")}
      {t("refresh.atLeast")} {@render number("ttlMax", "ttl", "refresh.ttlMax")} {t("refresh.minutes")}
    </div>
    {@render fieldError("ttl")}
    <p>{t("refresh.ttlHint")}</p>
  </div>
  <div class="setting">
    <strong>{t("refresh.lists")}</strong>
    <div class="sentence">{t("refresh.every")} {@render number("list", "list", "refresh.list")} {t("refresh.minutes")}</div>
    {@render fieldError("list")}
  </div>
</Section>

<Section title={t("refresh.protection")}>
  <div class="setting">
    <strong>{t("refresh.staleTitle")}</strong>
    <div class="sentence">{t("refresh.staleBefore")} {@render number("stale", "stale", "refresh.stale")} {t("refresh.staleAfter")}</div>
    {@render fieldError("stale")}
    {#if hints.domainSeconds !== null && hints.listSeconds !== null}
      <p class="calculated">{t("refresh.staleHint", { domains: duration(hints.domainSeconds), lists: duration(hints.listSeconds) })}</p>
    {/if}
    <p>{t("refresh.staleHelp")}</p>
  </div>
  <div class="setting">
    <strong>{t("refresh.sharp")}</strong>
    <div class="sentence">
      {t("refresh.holdShrink")} {@render number("shrink", "ratio", "refresh.shrink")} {t("refresh.times")}
      {t("refresh.holdGrow")} {@render number("grow", "ratio", "refresh.grow")} {t("refresh.times")}
    </div>
    {@render fieldError("ratio")}
    <p>{t("refresh.sharpHint")}</p>
  </div>
  <div class="setting">
    <strong>{t("refresh.subnets")}</strong>
    <div class="sentence">
      {t("refresh.widestBefore")} IPv4 /{@render number("widest4", "widest", "refresh.widest4")}
      {t("refresh.and")} IPv6 /{@render number("widest6", "widest", "refresh.widest6")}
    </div>
    {@render fieldError("widest")}
    {#if prefixCount}<p class="calculated">{t("refresh.subnetHint", { prefix: Number(form.widest4), count: prefixCount })}</p>{/if}
    <p>{t("refresh.subnetHelp")}</p>
  </div>
</Section>

<Section title={t("refresh.history")}>
  <div class="setting">
    <div class="sentence">
      {t("refresh.keepBefore")} {@render number("keepCount", "keepCount", "refresh.keepCount")}
      {t("refresh.keepWithin")} {@render number("keepDays", "keepDays", "refresh.keepDays")} {t("refresh.days")}
    </div>
    {@render fieldError("keepCount")}
    {@render fieldError("keepDays")}
    <p>{t("refresh.historyHint")}</p>
  </div>
  <div class="actions">
    <Button variant="text" disabled={saving} onclick={() => replaceForm(presetForm("normal"))}>{t("refresh.reset")}</Button>
    <SectionFooter {saving} error={error?.() ?? null} onsave={save} oncancel={() => replaceForm(initial)} />
  </div>
</Section>

<style>
  .setting { display: grid; gap: 6px; }
  .sentence { line-height: 2.5; }
  .number { display: inline-block; width: 7ch; vertical-align: middle; line-height: normal; }
  .sr-only { position: absolute; width: 1px; height: 1px; overflow: hidden; clip-path: inset(50%); }
  p { color: var(--muted); font-size: var(--text-size-sm); margin: 0; }
  p.calculated { color: var(--accent); }
  p.error { color: var(--danger); }
  .presets, .actions { display: flex; gap: 6px; flex-wrap: wrap; align-items: center; }
  .actions { justify-content: space-between; }
  .presets button, .custom {
    border: 0;
    border-radius: var(--radius-control);
    background: var(--seg);
    color: var(--text);
    font: inherit;
    padding: 6px 12px;
  }
  .presets button { cursor: pointer; }
  .presets button[aria-pressed="true"], .custom.active { background: var(--seg-on); color: var(--accent); }
  .presets button:focus-visible { outline: 2px solid var(--focus); }
</style>
