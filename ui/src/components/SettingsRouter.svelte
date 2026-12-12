<script lang="ts">
  import { onMount } from "svelte";
  import * as realApi from "../lib/server/api";
  import { trackDirty } from "../lib/shell/guard.svelte";
  import { matches } from "../lib/forms/tree";
  import { t, type Wording } from "../lib/i18n";
  import { toast } from "../lib/shell/toast.svelte";
  import type { Client, DetectedDevice, RouterCheck, RouterInfo } from "../lib/server/types";
  import Button from "../ui/Button.svelte";
  import Field from "../ui/Field.svelte";
  import Input from "../ui/Input.svelte";
  import KeyValue from "../ui/KeyValue.svelte";
  import Section from "../ui/Section.svelte";
  import Select from "../ui/Select.svelte";
  import Skeleton from "../ui/Skeleton.svelte";
  import SectionFooter from "./SectionFooter.svelte";

  interface Props {
    api: Pick<typeof realApi, "routerInfo" | "routerCheck" | "getRouterSettings" | "saveRouterSettings">;
    /** Devices the router knows: the UniFork device is one of them. */
    clients?: Client[];
  }
  let { api, clients = [] }: Props = $props();

  let info = $state<RouterInfo | null>(null);
  let error = $state<Wording | null>(null);
  let checking = $state(false);
  let result = $state<RouterCheck | null>(null);
  let checkError = $state<Wording | null>(null);

  /** The saved UniFork device, the choice in the form; "" is automatic. */
  let saved = $state("");
  let device = $state("");
  let detected = $state<DetectedDevice | null>(null);
  let deviceError = $state<Wording | null>(null);
  let savingDevice = $state(false);
  /** The user chose a device: a late answer of the load must not overwrite it. */
  let touched = false;
  const label = (c: Client) => `${c.name ?? c.mac}${c.ip ? ` (${c.ip})` : ""}`;
  /** Narrows the list; «Automatic» and the chosen device stay, so a search never changes the choice. */
  let query = $state("");
  const options = $derived([
    { value: "", label: t("router.selfDevice.auto") },
    ...clients.filter((c) => c.mac === device || matches(c, query)).map((c) => ({ value: c.mac, label: label(c) })),
  ]);
  /** What auto-detection found; shown only while "Automatic" is chosen. */
  const detectedText = $derived(
    detected
      ? detected.name && detected.ip
        ? t("router.selfDevice.detected", { name: detected.name, ip: detected.ip })
        : t("router.selfDevice.detectedNoName", { mac: detected.mac })
      : t("router.selfDevice.notDetected"),
  );

  trackDirty(() => device !== saved);

  async function saveDevice() {
    if (savingDevice) return;
    savingDevice = true;
    deviceError = null;
    const saving = device;
    try {
      await api.saveRouterSettings({ self_device: saving || null });
      // The choice may have changed while the request ran: then it stays unsaved.
      saved = saving;
      if (device === saving) toast(t("settings.saved"));
      // The save answer carries no detection: ask again for the fresh one.
      const s = await api.getRouterSettings();
      detected = s.detected;
    } catch (e) {
      deviceError = () => realApi.errorText(e);
    } finally {
      savingDevice = false;
    }
  }

  function cancel() {
    device = saved;
    deviceError = null;
  }

  onMount(() => {
    api.getRouterSettings().then(
      (s) => {
        saved = s.self_device ?? "";
        detected = s.detected;
        if (!touched) device = saved;
      },
      (e) => (deviceError = () => realApi.errorText(e)),
    );
    api.routerInfo().then(
      (i) => (info = i),
      (e) => (error = () => realApi.errorText(e)),
    );
  });

  const yesNo = (b: boolean) => (b ? t("router.yes") : t("router.no"));

  async function check() {
    if (checking) return;
    checking = true;
    result = null;
    checkError = null;
    try {
      result = await api.routerCheck();
    } catch (e) {
      checkError = () => realApi.errorText(e);
    } finally {
      checking = false;
    }
  }
</script>

{#if error}
  <p class="error" role="alert">{error()}</p>
{:else if !info}
  <Skeleton rows={2} height={120} label={t("settings.loading")} />
{:else}
  <!-- Only what the server names: no secret is ever in the answer, and none is read from it. -->
  <Section title={t("router.connection")}>
    <KeyValue label={t("router.kind")} value={info.kind} />
    <KeyValue label={t("router.controller")} value={info.controller} />
    <KeyValue label={t("router.site")} value={info.site} />
    <KeyValue label={t("router.auth")} value={info.auth === "token" ? t("router.auth.token") : t("router.auth.login")} />
    <KeyValue label={t("router.ca")} value={info.ca_pinned ? t("router.ca.pinned") : t("router.ca.open")} />
    <div class="check">
      <Button busy={checking} onclick={check}>{t("router.check")}</Button>
      {#if result?.ok}
        <span class="ok" role="status">{t("router.checked", { networks: result.networks, exits: result.exits, rules: result.rules })}</span>
      {:else if result}
        <span class="error" role="alert">{t("router.checkFailed", { error: result.error })}</span>
      {:else if checkError}
        <span class="error" role="alert">{checkError()}</span>
      {/if}
    </div>
  </Section>
  <Section title={t("router.caps")}>
    <KeyValue label={t("router.cap.killSwitch")} value={yesNo(info.capabilities.kill_switch)} />
    <KeyValue label={t("router.cap.routerDomains")} value={yesNo(info.capabilities.router_domains)} />
    <KeyValue
      label={t("router.cap.order")}
      value={info.capabilities.rule_order === "Explicit" ? t("router.cap.order.Explicit") : t("router.cap.order.Undocumented")}
    />
    <KeyValue label={t("router.cap.max")} value={String(info.capabilities.max_addresses)} />
  </Section>
  <Section title={t("router.selfDevice")}>
    <Field label={t("group.search")}>
      {#snippet children(id)}
        <Input {id} type="search" bind:value={query} onkeydown={(e) => e.key === "Enter" && e.preventDefault()} />
      {/snippet}
    </Field>
    <Field label={t("router.selfDevice.label")} hint={t("router.selfDevice.hint")} error={deviceError?.() ?? null}>
      {#snippet children(id)}
        <Select
          {id}
          bind:value={device}
          {options}
          onchange={() => {
            touched = true;
          }}
        />
      {/snippet}
    </Field>
    <!-- The line is always there: its height is reserved, the page does not jump. -->
    <p class="detected" aria-live="polite">
      {#if device === ""}{detectedText}{/if}
    </p>
    <SectionFooter saving={savingDevice} onsave={saveDevice} oncancel={cancel} />
  </Section>
{/if}

<style>
  .check {
    display: flex;
    align-items: center;
    gap: 12px;
    min-width: 0;
  }
  .ok {
    color: var(--ok);
  }
  .error {
    margin: 0;
    color: var(--danger);
  }
  .detected {
    margin: 0;
    min-height: 1.2em;
    color: var(--muted);
    font-size: 13px;
  }
</style>
