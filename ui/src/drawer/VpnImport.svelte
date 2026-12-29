<script lang="ts">
  // Import of a VPN into the router: a panel without tabs, one body and a footer. The router gets it at once, outside the plan.
  import * as realApi from "../lib/server/api";
  import { reportHeld } from "../lib/shell/held.svelte";
  import { t, type Wording } from "../lib/i18n";
  import type { Model, VpnBody } from "../lib/server/types";
  import { checkVpn, MAX_CONFIG_BYTES, serverText, tooLargeKey, type VpnErrors } from "../lib/forms/vpn";
  import Confirm from "../components/Confirm.svelte";
  import Button from "../ui/Button.svelte";
  import Field from "../ui/Field.svelte";
  import Input from "../ui/Input.svelte";
  import Section from "../ui/Section.svelte";
  import Select from "../ui/Select.svelte";
  import Textarea from "../ui/Textarea.svelte";
  import FooterSlot from "./FooterSlot.svelte";

  interface Props {
    model: Model;
    api?: Pick<typeof realApi, "createVpn">;
    /** The VPN exists on the router: re-read the model; `false` when the re-read failed. */
    onchanged: () => Promise<boolean> | void;
    /** The VPN was created: the drawer closes. */
    onclose: () => void;
  }
  let { model, api = realApi, onchanged, onclose }: Props = $props();

  let kind = $state<VpnBody["kind"]>("wireguard");
  let name = $state("");
  let config = $state("");
  let user = $state("");
  let password = $state("");
  let errors = $state<VpnErrors>({});
  let confirming = $state(false);
  let busy = $state(false);
  let error = $state<Wording | null>(null);
  reportHeld(() => busy || confirming);

  async function chooseFile(e: Event) {
    const file = (e.currentTarget as HTMLInputElement).files?.[0];
    if (!file) return;
    error = null;
    if (file.size > MAX_CONFIG_BYTES[kind]) {
      errors = { ...errors, config: tooLargeKey(kind) };
      return;
    }
    try {
      config = await file.text();
      errors = { ...errors, config: undefined };
    } catch {
      error = () => t("vpn.err.fileRead");
    }
  }

  function submit() {
    if (busy) return;
    errors = checkVpn({ kind, name, config, user, password }, model);
    error = null;
    confirming = Object.keys(errors).length === 0;
  }

  /** The text for a failed create; raw server text and the config never reach the page. */
  function failText(e: unknown): string {
    if (e instanceof realApi.ApiError) {
      if (e.status === 413) return t(tooLargeKey(kind));
      if (e.status === 502) return t("vpn.err.refused");
      const known = serverText(e.detail);
      if (known && e.status === 400) return t(known);
    }
    return realApi.errorText(e);
  }

  async function create() {
    confirming = false;
    if (busy) return;
    const body: VpnBody = { kind, name: name.trim(), config };
    if (kind === "openvpn") {
      body.user = user.trim();
      body.password = password;
    }
    // Whatever happens next, the password does not stay in the form (V3).
    password = "";
    busy = true;
    // Taken now: read after the await, the prop could close a drawer opened meanwhile.
    const close = onclose;
    try {
      await api.createVpn(body);
      await onchanged();
      close();
    } catch (e) {
      error = () => failText(e);
      // An Unverified create may still have happened: show what the router has.
      void onchanged();
    } finally {
      busy = false;
    }
  }
</script>

<!-- Enter in a text field creates, as the footer's button does (it is outside the form). -->
<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<form
  onkeydown={(e) => {
    if (e.key === "Enter" && !e.defaultPrevented && e.target instanceof HTMLInputElement && e.target.type !== "file" && e.target.type !== "checkbox" && e.target.type !== "radio") {
      e.preventDefault();
      submit();
    }
  }}
  onsubmit={(e) => {
    e.preventDefault();
    submit();
  }}
>
  <Section>
    <Field label={t("vpn.kind")}>
      {#snippet children(id)}
        <Select
          {id}
          bind:value={kind}
          disabled={busy}
          options={[
            { value: "wireguard", label: "WireGuard" },
            { value: "openvpn", label: "OpenVPN" },
          ]}
        />
      {/snippet}
    </Field>
    <Field label={t("common.name")} error={errors.name ? t(errors.name) : null}>
      {#snippet children(id)}<Input {id} bind:value={name} disabled={busy} invalid={!!errors.name} />{/snippet}
    </Field>
  </Section>

  <Section>
    <Field label={t("vpn.file")}>
      {#snippet children(id)}<input {id} type="file" disabled={busy} onchange={chooseFile} />{/snippet}
    </Field>
    <Field label={t("vpn.config")} error={errors.config ? t(errors.config) : null}>
      {#snippet children(id)}
        <Textarea {id} bind:value={config} disabled={busy} rows={8} spellcheck={false} invalid={!!errors.config} />
      {/snippet}
    </Field>
  </Section>

  {#if kind === "openvpn"}
    <Section>
      <Field label={t("vpn.user")} error={errors.credentials ? t(errors.credentials) : null}>
        {#snippet children(id)}<Input {id} bind:value={user} disabled={busy} invalid={!!errors.credentials} />{/snippet}
      </Field>
      <Field label={t("vpn.password")}>
        {#snippet children(id)}<Input {id} type="password" bind:value={password} disabled={busy} />{/snippet}
      </Field>
      <p class="note">{t("vpn.passwordNote")}</p>
    </Section>
  {/if}
</form>

<FooterSlot>
  <span class="note error" role={error ? "alert" : undefined}>{error?.() ?? ""}</span>
  <Button variant="primary" {busy} onclick={submit}>{t("vpn.create")}</Button>
</FooterSlot>

{#if confirming}
  <Confirm
    title={t("vpn.createTitle", { name: name.trim() })}
    lines={[t("vpn.createNow")]}
    confirmLabel={t("vpn.create")}
    onconfirm={create}
    oncancel={() => (confirming = false)}
  />
{/if}

<style>
  form {
    display: contents;
  }
  .note {
    margin: 0;
    font-size: var(--text-size-sm);
    color: var(--muted);
  }
  /* The failure sits left of the button in the footer: nothing under it moves. */
  span.error {
    flex: 1;
    min-width: 0;
    color: var(--danger);
    overflow-wrap: anywhere;
  }
</style>
