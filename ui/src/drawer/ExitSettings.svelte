<script lang="ts">
  // The «Settings» tab of an exit: its label (saved by «Save») and, apart, the router's own actions
  // (switch the exit on or off, delete a VPN), which write at once and are no draft.
  import { trackDirty } from "../lib/shell/guard.svelte";
  import { reportHeld } from "../lib/shell/held.svelte";
  import * as realApi from "../lib/server/api";
  import { vpnInUseText } from "../lib/forms/destination";
  import { t, type Wording } from "../lib/i18n";
  import { destinationsOnExit, destinationTitles, exitConsequence, exitTitle } from "../lib/model/model";
  import type { Model } from "../lib/server/types";
  import Confirm from "../components/Confirm.svelte";
  import Button from "../ui/Button.svelte";
  import Checkbox from "../ui/Checkbox.svelte";
  import Field from "../ui/Field.svelte";
  import Input from "../ui/Input.svelte";
  import Section from "../ui/Section.svelte";
  import DrawerFooter from "./DrawerFooter.svelte";

  interface Props {
    model: Model;
    exitId: string;
    api?: Pick<typeof realApi, "setExitEnabled" | "setExitLabel" | "deleteVpn">;
    /** An action succeeded: re-read the model; `false` when the re-read failed. */
    onchanged: () => Promise<boolean> | void;
    onclose: () => void;
  }
  let { model, exitId, api = realApi, onchanged, onclose }: Props = $props();

  const exit = $derived(model.exits.find((e) => e.id === exitId));
  /** What the router sends through the exit now: what a toggle changes. */
  const affected = $derived(destinationsOnExit(model, exitId));
  const vpn = $derived(exit?.kind === "WireGuard" || exit?.kind === "OpenVpn");

  let label = $state("");
  let dirty = $state(false);
  // Unsaved edits: leaving the drawer asks first (S2); the mark goes when the form does.
  trackDirty(() => dirty);
  // Follow the model until the operator starts typing; a poll never wipes typed text (S5).
  $effect(() => {
    const stored = exit?.label ?? "";
    if (!dirty) label = stored;
  });

  let confirming = $state(false);
  let deleting = $state(false);
  let error = $state<Wording | null>(null);
  let busy = $state(false);
  let saving = $state(false);
  const titles = $derived(destinationTitles(model));

  /** `true` once the action succeeded and the new model arrived. */
  async function run(action: () => Promise<void>, rereadOnFail = false): Promise<boolean> {
    if (busy || saving) return false;
    busy = true;
    error = null;
    try {
      await action();
      return (await onchanged()) !== false;
    } catch (e) {
      // A delete may have happened though it failed (Unverified): show what the router has.
      if (rereadOnFail) void onchanged();
      error = () => vpnInUseText(e, titles) ?? realApi.errorText(e);
      return false;
    } finally {
      busy = false;
    }
  }

  async function save() {
    if (!exit || busy || saving || !dirty) return;
    const next = label.trim();
    if (next === (exit.label ?? "")) {
      dirty = false;
      return;
    }
    saving = true;
    error = null;
    try {
      await api.setExitLabel(exitId, next);
      // Until the new model arrives the typed text stays; a failed re-read keeps it.
      if ((await onchanged()) !== false) dirty = false;
    } catch (e) {
      error = () => realApi.errorText(e);
    } finally {
      saving = false;
    }
  }

  function cancel() {
    error = null;
    dirty = false;
  }

  async function confirmDelete() {
    deleting = false;
    // Taken now: read after the await, the prop could close a panel opened meanwhile.
    const close = onclose;
    // The VPN is gone from the router: the panel has nothing left to show.
    if (await run(() => api.deleteVpn(exitId), true)) {
      dirty = false;
      close();
    }
  }

  async function confirmToggle() {
    if (!exit) return;
    confirming = false;
    // A failed toggle may still have reached the router (Unverified): re-read.
    await run(() => api.setExitEnabled(exitId, !exit.enabled), true);
  }
  // A request runs or a Confirm is up: the drawer stays as it is until it ends.
  reportHeld(() => busy || saving || confirming || deleting);
</script>

{#if !exit}
  <p>{t("exit.notFound")}</p>
{:else}
  <Section title={t("drawer.section.main")}>
    <Field label={t("exit.label")}>
      {#snippet children(id)}
        <Input
          {id}
          bind:value={label}
          oninput={() => (dirty = true)}
          disabled={busy || saving}
          placeholder={exit.name}
          onkeydown={(e) => {
            if (e.key !== "Enter") return;
            e.preventDefault();
            void save();
          }}
        />
      {/snippet}
    </Field>
  </Section>

  <!-- The router does not switch its WAN from here: status only. -->
  {#if exit.kind !== "Wan"}
    <Section title={t("drawer.section.router")}>
      <Checkbox
        checked={exit.enabled}
        label={t("exit.enabled")}
        disabled={busy || saving}
        onclick={(e) => {
          e.preventDefault();
          confirming = true;
        }}
      />
      {#if vpn}<Button variant="danger" disabled={saving} onclick={() => (deleting = true)}>{t("vpn.delete")}</Button>{/if}
    </Section>
  {/if}

  <DrawerFooter {saving} error={error?.()} onsave={save} oncancel={cancel} />
{/if}

{#if confirming && exit && exit.kind !== "Wan"}
  <Confirm
    title={t(exit.enabled ? "exit.turnOffTitle" : "exit.turnOnTitle", { name: exitTitle(exit) })}
    lines={affected.map((c) => `${c.title} — ${exitConsequence(c, !exit.enabled)}`)}
    confirmLabel={exit.enabled ? t("exit.turnOff") : t("exit.turnOn")}
    onconfirm={confirmToggle}
    oncancel={() => (confirming = false)}
  />
{/if}

{#if deleting && exit}
  <Confirm
    title={t("vpn.deleteTitle", { name: exitTitle(exit) })}
    lines={[t("vpn.deleteNow")]}
    confirmLabel={t("vpn.delete")}
    onconfirm={confirmDelete}
    oncancel={() => (deleting = false)}
  />
{/if}

<style>
  p {
    margin: 0;
    font-size: var(--text-size-base);
  }
</style>
