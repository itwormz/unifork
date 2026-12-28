<script lang="ts">
  import { nextBackupLocalTime } from "../lib/forms/backup-time";
  import { untrack } from "svelte";
  import { lang, t, type Wording } from "../lib/i18n";
  import { errorText } from "../lib/server/api";
  import type { BackupSettings } from "../lib/server/types";
  import { trackDirty } from "../lib/shell/guard.svelte";
  import { toast } from "../lib/shell/toast.svelte";
  import Checkbox from "../ui/Checkbox.svelte";
  import Input from "../ui/Input.svelte";
  import Segmented from "../ui/Segmented.svelte";
  import Select from "../ui/Select.svelte";
  import Section from "../ui/Section.svelte";
  import Switch from "../ui/Switch.svelte";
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
  let keep = $state(String(untrack(() => settings.keep)));
  let saving = $state(false);
  let error = $state<Wording | null>(null);

  /** The days to keep, as a number; NaN while the field is empty. */
  const days = $derived(keep.trim() === "" ? NaN : Number(keep));
  const scheduledWeekday = $derived(form.schedule === "weekly" ? form.weekday : undefined);
  const localTime = $derived(nextBackupLocalTime(time, scheduledWeekday));

  const dirty = $derived(time !== formatTime(settings.minute) || days !== settings.keep
    || form.enabled !== settings.enabled || form.schedule !== settings.schedule
    || form.weekday !== settings.weekday || form.before_apply !== settings.before_apply
    || form.before_restore !== settings.before_restore || form.before_update !== settings.before_update);
  trackDirty(() => dirty);

  const modes = ["off", "daily", "weekly"] as const;
  const options = $derived(modes.map((value) => ({ value, label: t(`backups.${value}`) })));

  const weekdays = $derived(Array.from({ length: 7 }, (_, day) => ({
    value: String(day),
    label: new Intl.DateTimeFormat(lang.current, { weekday: "long", timeZone: "UTC" }).format(new Date(Date.UTC(2026, 0, 5 + day))),
  })));

  function reset() {
    form = { ...settings };
    time = formatTime(settings.minute);
    keep = String(settings.keep);
    error = null;
  }

  async function save() {
    if (!dirty || saving || disabled) return;
    if (!/^([01]\d|2[0-3]):[0-5]\d$/.test(time) || !Number.isInteger(days) || days < 1 || days > 365) {
      error = () => t("backups.invalidPolicy");
      return;
    }
    const [hours, minutes] = time.split(":").map(Number);
    saving = true;
    error = null;
    try {
      await onsave({ ...form, keep: days, minute: hours * 60 + minutes });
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
    <Switch bind:checked={form.enabled} label={t("backups.enabled")} />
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
          <span class="weekday"><Select value={String(form.weekday)} label={t("backups.weekday")} options={weekdays} onchange={(e) => (form.weekday = Number((e.currentTarget as HTMLSelectElement).value))} /></span>
        {/if}
        {#if form.schedule !== "off"}
          <label class="row">{t("backups.at")} <Input type="time" label={t("backups.time")} bind:value={time} /> UTC
            {#if localTime}<span>— {t("backups.localTime", { time: localTime })}</span>{/if}
          </label>
        {/if}
      </div>
    </fieldset>
    <fieldset disabled={!form.enabled}>
      <legend>{t("backups.events")}</legend>
      <Checkbox bind:checked={form.before_apply} label={t("backups.beforeApply")} />
      <Checkbox bind:checked={form.before_update} label={t("backups.beforeUpdate")} />
      <Checkbox bind:checked={form.before_restore} label={t("backups.beforeRestore")} />
    </fieldset>
    <fieldset>
      <legend>{t("backups.retention")}</legend>
      <label class="row">{t("backups.keepLast")} <span class="keep"><Input type="number" min={1} max={365} bind:value={keep} /></span> {t("backups.keepSuffix")}</label>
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
  .keep { width: 5em; }
  .weekday { min-width: 10em; }
  p { margin: 0; color: var(--muted); font-size: var(--text-size-sm); }
</style>
