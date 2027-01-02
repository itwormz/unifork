<script lang="ts">
  import { t, type Wording } from "../lib/i18n";
  import { confirmSettingsImport, errorText, exportSettings, previewSettingsImport } from "../lib/server/api";
  import type { SettingsImportPreview } from "../lib/server/types";
  import Button from "../ui/Button.svelte";
  import Section from "../ui/Section.svelte";
  import Confirm from "./Confirm.svelte";

  let { pendingCount, onimport }: { pendingCount: number; onimport?: () => void } = $props();
  let picker: HTMLInputElement;
  let busy = $state(false);
  let error = $state<Wording | null>(null);
  let status = $state<Wording | null>(null);
  let pending = $state<{ file: File; preview: SettingsImportPreview } | null>(null);

  const actions = ["added", "changed", "removed"] as const;

  async function run(action: () => Promise<void>) {
    if (busy) return;
    busy = true;
    error = null;
    status = null;
    try {
      await action();
    } catch (failure) {
      error = () => errorText(failure);
    } finally {
      busy = false;
    }
  }

  function download() {
    void run(async () => {
      const blob = await exportSettings();
      const url = URL.createObjectURL(blob);
      const link = document.createElement("a");
      link.href = url;
      link.download = `unifork-settings-${new Date().toISOString().slice(0, 10)}.json`;
      link.click();
      URL.revokeObjectURL(url);
    });
  }

  function selected(event: Event & { currentTarget: HTMLInputElement }) {
    const file = event.currentTarget.files?.[0];
    event.currentTarget.value = "";
    if (!file) return;
    if (file.size > 8 * 1024 ** 2) {
      status = null;
      error = () => t("transfer.tooLarge");
      return;
    }
    void run(async () => {
      pending = { file, preview: await previewSettingsImport(file) };
    });
  }

  function confirm() {
    const action = pending;
    if (!action) return;
    pending = null;
    void run(async () => {
      const result = await confirmSettingsImport(action.file, action.preview);
      status = result.changes.length ? () => t("transfer.ready") : () => t("transfer.unchanged");
      onimport?.();
    });
  }
</script>

<Section title={t("transfer.title")}>
  <p>{t("transfer.scope")}</p>
  {#if pendingCount > 0}<p>{t("transfer.appliedOnly")}</p>{/if}
  <div class="actions">
    <Button disabled={busy} onclick={download}>{t("transfer.export")}</Button>
    <input bind:this={picker} type="file" accept=".json,application/json" hidden onchange={selected} />
    <Button disabled={busy} onclick={() => picker.click()}>{t("transfer.import")}</Button>
  </div>
  <p>{t("transfer.hint")}</p>
  {#if status}<p role="status">{status()}</p>{/if}
  {#if error}<p class="error" role="alert">{error()}</p>{/if}
</Section>

{#if pending}
  <Confirm
    title={t("transfer.preview")}
    confirmLabel={t(pending.preview.replaces_drafts ? "transfer.confirmReplace" : "transfer.confirm")}
    onconfirm={confirm}
    oncancel={() => pending = null}
  >
    {#if pending.preview.replaces_drafts}
      <p class="replace">{t("transfer.replaceDrafts")}</p>
    {/if}
    {#each actions as action (action)}
      {const changes = $derived(pending.preview.changes.filter((change) => change.action === action))}
      <h4>{t(`transfer.${action}`, { n: changes.length })}</h4>
      {#if changes.length}
        <ul>
          {#each changes as { kind, name }}
            <li>{t(`transfer.kind.${kind}`, { name })}</li>
          {/each}
        </ul>
      {/if}
    {/each}
    {#if pending.preview.unresolved.length}
      <h4>{t("transfer.unresolved")}</h4>
      <ul>
        {#each pending.preview.unresolved as { code, name, reference }}
          <li>{t(`transfer.missing.${code}`, { name, reference })}</li>
        {/each}
      </ul>
    {/if}
    {#if pending.preview.warnings.length}
      <h4>{t("transfer.warnings")}</h4>
      <ul>
        {#each pending.preview.warnings as { code, name }}
          <li>{t(`transfer.warning.${code}`, { name })}</li>
        {/each}
      </ul>
    {/if}
  </Confirm>
{/if}

<style>
  p { margin: 0; color: var(--muted); font-size: var(--text-size-sm); }
  .actions { display: flex; flex-wrap: wrap; gap: 8px; }
  h4 { margin: 8px 0 4px; font-size: var(--text-size-base); }
  ul { margin: 0 0 8px; padding-inline-start: 20px; font-size: var(--text-size-base); overflow-wrap: anywhere; }
  .replace { margin-block: 0 8px; color: var(--text); font-size: var(--text-size-md); }
  .error { color: var(--danger); }
</style>
