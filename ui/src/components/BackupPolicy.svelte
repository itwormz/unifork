<script lang="ts">
  import { nextBackupLocalTime } from "../lib/forms/backup-time";
  import { untrack } from "svelte";
  import { lang, t, type Wording } from "../lib/i18n";
  import { errorText } from "../lib/server/api";
  import type { BackupSettings } from "../lib/server/types";
  import { trackDirty } from "../lib/shell/guard.svelte";
  import { toast } from "../lib/shell/toast.svelte";
  import Segmented from "../ui/Segmented.svelte";
  import Section from "../ui/Section.svelte";
  import SectionFooter from "./SectionFooter.svelte";

  interface Props {
    settings: BackupSettings;
    disabled: boolean;
    onsave: (next: BackupSettings) => Promise<void>;
  }

  let { settings, disabled, onsave }: Props = $props();
  const formatTime = (minute: number) => [Math.floor(minute / 60), minute % 60].map((n) => String(n).padStart(2, "0")).join(":");
  let form = $state({ ...untrack(() => settings) });
  let time = $state(formatTime(untrack(() => settings.minute)));
  let keep = $state<number | undefined>(untrack(() => settings.keep));
  let saving = $state(false);
  let error = $state<Wording | null>(null);

  const scheduledWeekday = $derived(form.schedule === "weekly" ? form.weekday : undefined);
  const localTime = $derived(nextBackupLocalTime(time, scheduledWeekday));

  const dirty = $derived(time !== formatTime(settings.minute) || keep !== settings.keep
    || form.enabled !== settings.enabled || form.schedule !== settings.schedule
    || form.weekday !== settings.weekday || form.before_apply !== settings.before_apply
    || form.before_restore !== settings.before_restore || form.before_update !== settings.before_update);
  trackDirty(() => dirty);

  const modes = ["off", "daily", "weekly"] as const;
  const options = $derived(modes.map((value) => ({ value, label: t(`backups.${value}`) })));

  const weekdays = $derived(Array.from({ length: 7 }, (_, day) =>
    new Intl.DateTimeFormat(lang.current, { weekday: "long", timeZone: "UTC" })
      .format(new Date(Date.UTC(2026, 0, 5 + day)))));

  function reset() {
    form = { ...settings };
    time = formatTime(settings.minute);
    keep = settings.keep;
    error = null;
  }

  async function save() {
    if (!dirty || saving || disabled) return;
    if (!/^([01]\d|2[0-3]):[0-5]\d$/.test(time) || keep === undefined || !Number.isInteger(keep) || keep < 1 || keep > 365) {
      error = () => t("backups.invalidPolicy");
      return;
    }
    const [hours, minutes] = time.split(":").map(Number);
    saving = true;
    error = null;
    try {
      await onsave({ ...form, keep, minute: hours * 60 + minutes });
      reset();
      toast(t("settings.saved"));
    } catch (failure) {
      error = () => errorText(failure);
    } finally {
      saving = false;
    }
  }
</script>

<Section title={t("backups.automatic")}>
  <fieldset disabled={disabled || saving}>
    <label class="row"><input type="checkbox" role="switch" bind:checked={form.enabled} />{t("backups.enabled")}</label>
    <fieldset disabled={!form.enabled}>
      <legend>{t("backups.schedule")}</legend>
      <div class="row">
        <Segmented value={form.schedule} {options} label={t("backups.schedule")}
          disabled={!form.enabled || saving || disabled}
          onchange={(value) => {
            const schedule = modes.find((mode) => mode === value);
            if (schedule) form.schedule = schedule;
          }} />
        {#if form.schedule === "weekly"}
          <select aria-label={t("backups.weekday")} bind:value={form.weekday}>
            {#each weekdays as name, day (day)}<option value={day}>{name}</option>{/each}
          </select>
        {/if}
        {#if form.schedule !== "off"}
          <label class="row">{t("backups.at")} <input type="time" aria-label={t("backups.time")} bind:value={time} /> UTC
            {#if localTime}<span>— {t("backups.localTime", { time: localTime })}</span>{/if}
          </label>
        {/if}
      </div>
    </fieldset>
    <fieldset disabled={!form.enabled}>
      <legend>{t("backups.events")}</legend>
      <label class="row"><input type="checkbox" bind:checked={form.before_apply} />{t("backups.beforeApply")}</label>
      <label class="row"><input type="checkbox" bind:checked={form.before_update} />{t("backups.beforeUpdate")}</label>
      <label class="row"><input type="checkbox" bind:checked={form.before_restore} />{t("backups.beforeRestore")}</label>
    </fieldset>
    <fieldset>
      <legend>{t("backups.retention")}</legend>
      <label class="row">{t("backups.keepLast")} <input type="number" min="1" max="365" bind:value={keep} /> {t("backups.keepSuffix")}</label>
      <p>{t("backups.manualRetention")}</p>
    </fieldset>
  </fieldset>
  <SectionFooter {saving} error={error?.() ?? null} onsave={save} oncancel={reset} />
</Section>

<style>
  fieldset { display: grid; gap: 8px; min-width: 0; margin: 0; border: 0; padding: 0; }
  fieldset fieldset { margin-top: 8px; }
  legend { padding: 0 0 6px; font-weight: 600; }
  .row { display: flex; flex-wrap: wrap; align-items: center; gap: 6px; }
  input, select { font: inherit; }
  input[type="number"], input[type="time"], select {
    border: 1px solid var(--line); border-radius: var(--radius-field); background: var(--seg); color: var(--text); padding: 4px 6px;
  }
  input[type="number"] { width: 5em; }
  p { margin: 0; color: var(--muted); font-size: var(--text-size-sm); }
</style>
