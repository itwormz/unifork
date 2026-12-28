<script lang="ts">
  import { onMount } from "svelte";
  import { lang, t, type Wording } from "../lib/i18n";
  import { checkUpdates, errorText, getAbout, getUpdateStatus, installUpdate, setAutomaticUpdates, setUpdatesEnabled } from "../lib/server/api";
  import type { About, UpdateStatus } from "../lib/server/types";
  import { diagnostics } from "../lib/model/diagnostics";
  import Button from "../ui/Button.svelte";
  import Section from "../ui/Section.svelte";
  import Skeleton from "../ui/Skeleton.svelte";
  import Confirm from "./Confirm.svelte";
  import { toast } from "../lib/shell/toast.svelte";

  interface Props {
    updates?: UpdateStatus | null;
    onupdates?: (value: UpdateStatus) => void;
  }
  let { updates = null, onupdates }: Props = $props();

  let info = $state<About | null>(null);
  let loadError = $state<Wording | null>(null);
  let updateError = $state<Wording | null>(null);
  let local = $state<UpdateStatus | null>(null);
  let status = $derived(local ?? updates);
  let installation = $derived(status?.installation);
  let installing = $derived(installation?.state === "installing" || installation?.state === "restarting");
  let busy = $state(false);
  let showNotes = $state(false);
  let confirmVersion = $state<string | null>(null);
  let revision = 0;

  const project = "https://github.com/itwormz/unifork";

  function accept(value: UpdateStatus) {
    local = value;
    onupdates?.(value);
  }

  onMount(() => {
    getAbout().then((value) => (info = value), (error) => (loadError = () => errorText(error)));
    if (!updates) getUpdateStatus().then(accept, (error) => (updateError = () => errorText(error)));
    let mounted = true;
    let polling = false;
    const timer = setInterval(async () => {
      if (busy || polling || info?.install_method !== "systemd") return;
      const started = revision;
      polling = true;
      try {
        const [next, about] = await Promise.all([getUpdateStatus(), getAbout()]);
        if (!mounted || started !== revision) return;
        if (info && about.version !== info.version) {
          window.location.reload();
          return;
        }
        accept(next);
      } catch {
        // The server can be temporarily unreachable while systemd restarts it.
      } finally {
        polling = false;
      }
    }, 3000);
    return () => {
      mounted = false;
      clearInterval(timer);
    };
  });

  async function change(action: () => Promise<UpdateStatus>) {
    if (busy) return;
    busy = true;
    revision += 1;
    updateError = null;
    try {
      accept(await action());
    } catch (error) {
      updateError = () => errorText(error);
    } finally {
      busy = false;
    }
  }

  function confirmInstall(version: string) {
    confirmVersion = null;
    void change(() => installUpdate(version));
  }

  async function copy(info: About) {
    try {
      await navigator.clipboard.writeText(diagnostics(info));
      toast(t("about.copied"));
    } catch {
      toast(t("about.copyFailed"));
    }
  }

  const size = (bytes: number) => {
    const [unit, scale] = bytes >= 1024 ** 2 ? ["megabyte", 1024 ** 2] : bytes >= 1024 ? ["kilobyte", 1024] : ["byte", 1];
    return new Intl.NumberFormat(lang.current, { style: "unit", unit, maximumFractionDigits: 1 }).format(bytes / scale);
  };

  function uptime(seconds: number) {
    const days = Math.floor(seconds / 86400);
    const hours = Math.floor(seconds / 3600) % 24;
    const minutes = Math.floor(seconds / 60) % 60;
    if (days) return t("about.uptimeDays", { days, hours });
    return t("about.uptimeHours", { hours, minutes });
  }
</script>

{#if loadError}
  <p role="alert">{loadError()}</p>
{:else if !info}
  <Skeleton rows={2} height={120} label={t("settings.loading")} />
{:else}
  <Section>
    <div class="hero">
      <img src="/assets/brand/unifork/favicon.svg" alt="" width="58" height="58" />
      <div>
        <h2>{t("about.name")} <span class="version">{info.version}</span></h2>
        <p class="hint">{t("about.description")}</p>
        <p class="hint">{t("about.build", { commit: info.commit, date: info.date, target: info.target })}</p>
      </div>
    </div>
  </Section>
  <Section>
    <div class="row heading">
      <h3>{t("about.updates")}</h3>
      <Button variant="text" {busy} disabled={!status?.enabled} onclick={() => change(checkUpdates)}>{t("about.checkNow")}</Button>
    </div>
    <p class="row" role="status">
      {#if status?.available && status.latest}
        <span class="dot" aria-hidden="true"></span>
        <strong class="accent">{t("about.available", { version: status.latest.version })}</strong>
      {:else if status?.enabled === false}
        {t("about.disabled")}
      {:else if status?.checked_at && !status.failed}
        {t(status.latest ? "about.current" : "about.noReleases")}
      {:else if !status?.failed}
        {t("about.pending")}
      {/if}
      {#if status?.enabled && status.failed}<span class="error">{t("about.checkFailed")}</span>{/if}
    </p>
    {#if status?.latest && status.enabled}
      {@const release = status.latest}
      <div class="row">
        {#if status.available && !status.unavailable}
          <Button variant="primary" disabled={busy || installing} onclick={() => confirmVersion = release.version}>
            {t("about.installVersion", { version: release.version })}
          </Button>
        {/if}
        <Button onclick={() => (showNotes = !showNotes)}>{t(showNotes ? "about.hideNotes" : "about.notes")}</Button>
        {#if showNotes && release.url.startsWith(`${project}/releases/tag/`)}
          <a href={release.url} target="_blank" rel="noreferrer">{t("about.releasePage")}</a>
        {/if}
      </div>
      {#if showNotes}<p class="notes">{release.notes || t("about.noNotes")}</p>{/if}
    {/if}
    <label class="row switch">
      <input type="checkbox" role="switch" checked={status?.enabled ?? true} disabled={busy || !status}
        onclick={(event) => {
          event.preventDefault();
          if (status) void change(() => setUpdatesEnabled(!status?.enabled));
        }} />
      {t("about.checkEnabled")}
    </label>
    <label class="row switch">
      <input type="checkbox" role="switch" checked={status?.automatic ?? false}
        disabled={busy || installing || !status || !!status.unavailable}
        aria-describedby={status?.unavailable ? "update-unavailable" : undefined}
        onclick={(event) => {
          event.preventDefault();
          if (status) void change(() => setAutomaticUpdates(!status?.automatic));
        }} />
      {t("about.automatic")}
    </label>
    {#if status?.unavailable}
      <p class="hint" id="update-unavailable">{t(`about.unavailable.${status.unavailable}`)}</p>
    {/if}
    {#if installation?.state === "installing" || installation?.state === "restarting"}
      <p role="status">{t(`about.${installation.state}`)}</p>
    {:else if installation?.state === "failed"}
      <p class="error" role="alert">{t("about.installFailed")} {t(`about.failure.${installation.error}`)}</p>
    {/if}
    {#if updateError}<p class="error" role="alert">{updateError()}</p>{/if}
    {#if status?.checked_at}
      <p class="hint">{t("about.lastChecked", { date: new Date(status.checked_at * 1000).toLocaleString(lang.current) })}</p>
    {/if}
    <p class="hint">{t("about.schedule")}</p>
  </Section>
  <Section title={t("about.environment")}>
    <dl>
      <dt>{t("about.router")}</dt>
      <dd>{info.router_version ?? t("about.unknown")}</dd>
      <dt>{t("about.site")}</dt>
      <dd>{info.site}</dd>
      <dt>{t("about.install")}</dt>
      <dd>{t(`about.install.${info.install_method}`)}</dd>
      <dt>{t("about.target")}</dt>
      <dd>{info.target}</dd>
      <dt>{t("about.database")}</dt>
      <dd>{info.database_size_bytes === null ? t("about.unknown") : size(info.database_size_bytes)}</dd>
      <dt>{t("about.uptime")}</dt>
      <dd>{uptime(info.uptime_seconds)}</dd>
    </dl>
  </Section>
  <Section title={t("about.support")}>
    <div class="row">
      <Button onclick={() => info && copy(info)}>{t("about.copy")}</Button>
      <p class="hint">{t("about.copyHint")}</p>
    </div>
    <div class="row links">
      <a href={project} target="_blank" rel="noreferrer">{t("about.github")}</a>
      <a href={`${project}/issues`} target="_blank" rel="noreferrer">{t("about.issues")}</a>
      <a href={`${project}/releases`} target="_blank" rel="noreferrer">{t("about.changelog")}</a>
      <a href="https://github.com/sponsors/itwormz" target="_blank" rel="noreferrer">{t("about.sponsor")}</a>
    </div>
  </Section>
  <p class="hint legal">{t("about.legal")}</p>
{/if}

{#if confirmVersion}
  {@const version = confirmVersion}
  <Confirm
    title={t("about.confirmInstall", { version })}
    lines={[t("about.confirmRestart")]}
    confirmLabel={t("about.installVersion", { version })}
    onconfirm={() => confirmInstall(version)}
    oncancel={() => confirmVersion = null}
  />
{/if}

<style>
  .hero, .row { display: flex; align-items: center; gap: 8px; }
  .row { flex-wrap: wrap; }
  .heading { justify-content: space-between; }
  .hero img { flex: none; }
  h2, h3, p, dl, dd { margin: 0; }
  h2 { font-size: var(--text-size-xl); }
  h3 { font-size: var(--text-size-base); font-weight: 600; }
  .version {
    display: inline-block;
    margin-inline-start: 4px;
    padding: 1px 8px;
    border-radius: var(--radius-full);
    background: var(--seg);
    color: var(--accent);
    font-size: var(--text-size-sm);
    vertical-align: 2px;
  }
  .dot { width: 8px; height: 8px; border-radius: 50%; background: var(--accent); }
  .accent, a { color: var(--accent); }
  .hint, dt { color: var(--muted); }
  .hint { font-size: var(--text-size-sm); }
  .error { color: var(--danger); }
  dl { display: grid; grid-template-columns: auto minmax(0, 1fr); gap: 6px 16px; }
  dd, p { overflow-wrap: anywhere; }
  .switch { width: fit-content; }
  .switch input {
    appearance: none;
    width: 30px;
    height: 17px;
    border-radius: var(--radius-switch);
    background: var(--seg);
    border: 1px solid var(--muted);
    margin: 0;
    cursor: pointer;
  }
  .switch input::before {
    content: "";
    display: block;
    margin: 2px;
    width: 11px;
    height: 11px;
    border-radius: 50%;
    background: var(--muted);
  }
  .switch input:checked { background: var(--accent); border-color: var(--accent); }
  .switch input:checked::before { margin-inline-start: 15px; background: var(--on-accent); }
  .switch input:focus-visible { outline: 2px solid var(--focus); outline-offset: 2px; }
  .switch input:disabled { opacity: 0.5; cursor: default; }
  .links { gap: 8px 16px; }
  .notes { white-space: pre-wrap; }
  .legal { padding: 0 16px; }
</style>
