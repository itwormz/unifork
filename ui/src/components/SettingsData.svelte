<script lang="ts">
  import { onMount } from "svelte";
  import { lang, t, type Wording } from "../lib/i18n";
  import {
    backupSettings, backupUrl, createBackup, deleteBackup, errorText,
    listBackups, restoreBackup, saveBackupSettings, uploadBackup,
  } from "../lib/server/api";
  import type { BackupList } from "../lib/server/types";
  import { toast } from "../lib/shell/toast.svelte";
  import Button from "../ui/Button.svelte";
  import Section from "../ui/Section.svelte";
  import Skeleton from "../ui/Skeleton.svelte";
  import BackupPolicy from "./BackupPolicy.svelte";
  import Confirm from "./Confirm.svelte";
  import SettingsTransfer from "./SettingsTransfer.svelte";

  let { onrestore, onimport, pendingCount = 0 }: { onrestore?: () => void; onimport?: () => void; pendingCount?: number } = $props();

  let catalog = $state<BackupList | null>(null);
  let settings = $state<Awaited<ReturnType<typeof backupSettings>>>(null);
  let busy = $state(false);
  let error = $state<Wording | null>(null);
  let picker = $state<HTMLInputElement>();
  let pending = $state<{ kind: "restore"; source: string | File } | { kind: "delete"; id: string } | null>(null);

  onMount(() => {
    Promise.all([listBackups(), backupSettings()]).then(
      ([list, policy]) => { catalog = list; settings = policy; },
      (failure) => { error = () => errorText(failure); },
    );
  });

  async function change(action: () => Promise<void>) {
    if (busy) return;
    busy = true;
    error = null;
    try {
      await action();
      catalog = await listBackups();
    } catch (failure) {
      error = () => errorText(failure);
    } finally {
      busy = false;
    }
  }

  function selected(event: Event & { currentTarget: HTMLInputElement }) {
    const file = event.currentTarget.files?.[0];
    event.currentTarget.value = "";
    if (!file) return;
    if (file.size > 64 * 1024 ** 2) {
      error = () => t("backups.tooLarge");
      return;
    }
    pending = { kind: "restore", source: file };
  }

  function confirm() {
    const action = pending;
    pending = null;
    if (!action) return;
    if (action.kind === "delete") {
      void change(() => deleteBackup(action.id));
    } else {
      void change(async () => {
        if (typeof action.source === "string") await restoreBackup(action.source);
        else await uploadBackup(action.source);
        onrestore?.();
        toast(t("backups.restored"));
      });
    }
  }

  async function savePolicy(next: NonNullable<typeof settings>) {
    if (busy) return;
    busy = true;
    try {
      settings = await saveBackupSettings(next);
      catalog = await listBackups();
    } finally {
      busy = false;
    }
  }

  function size(bytes: number) {
    const [unit, scale] = bytes >= 1024 ** 2 ? ["megabyte", 1024 ** 2] : bytes >= 1024 ? ["kilobyte", 1024] : ["byte", 1];
    return new Intl.NumberFormat(lang.current, { style: "unit", unit, maximumFractionDigits: 1 }).format(bytes / scale);
  }
</script>

{#if error}<p class="error" role="alert">{error()}</p>{/if}
{#if !catalog}
  {#if !error}<Skeleton rows={2} height={120} label={t("settings.loading")} />{/if}
{:else if !catalog.available}
  <Section title={t("backups.title")}><p role="status">{t("backups.unavailable")}</p></Section>
{:else}
  <Section>
    <div class="heading row">
      <h3>{t("backups.title")}</h3>
      <div class="row">
        <input bind:this={picker} type="file" accept=".sqlite,.sqlite3,.db,application/octet-stream" hidden onchange={selected} />
        <Button disabled={busy} onclick={() => picker?.click()}>{t("backups.fromFile")}</Button>
        <Button variant="primary" disabled={busy} onclick={() => change(createBackup)}>{t("backups.create")}</Button>
      </div>
    </div>
    <p class="hint">{t("backups.scope")}</p>
    {#if catalog.backups.length}
      <ul aria-label={t("backups.title")}>
        {#each catalog.backups as backup (backup.id)}
          {const date = $derived(new Date(backup.created_at * 1000))}
          <li>
            <div class="row">
              <time datetime={date.toISOString()}>{date.toLocaleString(lang.current)}</time>
              <span class="tag">{t(`backups.reason.${backup.reason}`)}</span>
              <span class="hint">{size(backup.size)}</span>
            </div>
            <div class="actions row">
              <a href={backupUrl(backup.id)} download>{t("backups.download")}</a>
              <Button variant="text" disabled={busy} onclick={() => pending = { kind: "restore", source: backup.id }}>{t("backups.restore")}</Button>
              <Button variant="danger" disabled={busy} onclick={() => pending = { kind: "delete", id: backup.id }}>{t("backups.delete")}</Button>
            </div>
          </li>
        {/each}
      </ul>
    {:else}
      <p class="hint">{t("backups.empty")}</p>
    {/if}
    <p class="hint" role="status">{t("backups.status", {
      path: catalog.directory ?? "",
      size: size(catalog.backups.reduce((total, backup) => total + backup.size, 0)),
    })}</p>
  </Section>
  {#if settings}
    <BackupPolicy {settings} disabled={busy} onsave={savePolicy} />
  {/if}
{/if}

<SettingsTransfer {pendingCount} {onimport} />

{#if pending}
  <Confirm
    title={t(pending.kind === "restore" ? "backups.confirmRestore" : "backups.confirmDelete")}
    lines={pending.kind === "restore" ? [t("backups.restoreScope")] : []}
    confirmLabel={t(pending.kind === "restore" ? "backups.restore" : "backups.delete")}
    onconfirm={confirm}
    oncancel={() => pending = null}
  />
{/if}

<style>
  .row { display: flex; flex-wrap: wrap; align-items: center; gap: 8px; }
  .heading, li { justify-content: space-between; }
  h3, ul, p { margin: 0; }
  h3 { font-size: var(--text-size-base); font-weight: 600; }
  ul { padding: 0; list-style: none; }
  li { display: flex; flex-wrap: wrap; gap: 4px 12px; align-items: center; padding: 6px 0; border-top: 1px solid var(--line); }
  li:last-child { border-bottom: 1px solid var(--line); }
  .actions { gap: 0; }
  .actions a { color: var(--text-button); padding: 8px; }
  .tag { background: var(--seg); border-radius: var(--radius-inner); padding: 2px 6px; font-size: var(--text-size-sm); }
  .hint { color: var(--muted); font-size: var(--text-size-sm); overflow-wrap: anywhere; }
  .error { color: var(--danger); }
</style>
