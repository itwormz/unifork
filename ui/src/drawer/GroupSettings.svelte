<script lang="ts">
  // The «Settings» tab of a group: the name and the members (networks and devices).
  import { trackDirty } from "../lib/shell/guard.svelte";
  import { reportHeld } from "../lib/shell/held.svelte";
  import * as realApi from "../lib/server/api";
  import { checkName, inUseText } from "../lib/forms/destination";
  import { t, type Wording } from "../lib/i18n";
  import { current, destinationsOf, destinationTitles, inDestinations } from "../lib/model/model";
  import type { Model } from "../lib/server/types";
  import Confirm from "../components/Confirm.svelte";
  import DeviceTree from "../components/DeviceTree.svelte";
  import Button from "../ui/Button.svelte";
  import Checkbox from "../ui/Checkbox.svelte";
  import Field from "../ui/Field.svelte";
  import Input from "../ui/Input.svelte";
  import Section from "../ui/Section.svelte";
  import DrawerFooter from "./DrawerFooter.svelte";

  interface Props {
    model: Model;
    /** The group to edit; `null` opens the form for a new one. */
    groupId: number | null;
    api?: Pick<typeof realApi, "saveGroup" | "remove">;
    /** An action succeeded: re-read the model; `false` when the re-read failed. */
    onchanged: () => Promise<boolean> | void;
    onclose: () => void;
  }
  let { model, groupId, api = realApi, onchanged, onclose }: Props = $props();

  const entry = $derived(groupId === null ? undefined : model.groups.find((s) => current(s)?.id === groupId));
  const group = $derived(entry ? current(entry) : null);
  const affected = $derived(groupId === null ? [] : destinationsOf(model, "group", groupId));

  let name = $state("");
  let all = $state(false);
  let networks = $state<string[]>([]);
  let devices = $state<string[]>([]);
  let dirty = $state(false);
  // Unsaved edits: leaving the drawer asks first (S2); the mark goes when the form does.
  trackDirty(() => dirty);
  // Follow the model until the operator starts editing; a poll never wipes the form (S5).
  $effect(() => {
    if (dirty || !group) return;
    name = group.name;
    all = group.members === "All";
    networks = group.members === "All" ? [] : [...group.members.Some.networks];
    devices = group.members === "All" ? [] : [...group.members.Some.devices];
  });

  /** Members the router does not list any more: kept, and removable here. */
  const unknown = $derived(devices.filter((mac) => !model.clients.some((c) => c.mac === mac)));

  let error = $state<Wording | null>(null);
  let attempted = $state(false);
  let busy = $state(false);
  let deleting = $state(false);
  const marked = $derived(entry?.draft === "Delete");
  const locked = $derived(busy || marked);

  const nameCheck = $derived(checkName(name));
  const empty = $derived(!all && networks.length === 0 && devices.length === 0);

  /**
   * `failed` when the action failed; `saved` when it succeeded but the model
   * could not be re-read; `fresh` once the new model arrived.
   */
  async function run(
    action: () => Promise<unknown>,
    titles?: Record<number, string>,
  ): Promise<"failed" | "saved" | "fresh"> {
    if (busy) return "failed";
    busy = true;
    error = null;
    try {
      try {
        await action();
      } catch (e) {
        error = () => (titles && inUseText(e, titles)) || realApi.errorText(e);
        return "failed";
      }
      return (await onchanged()) === false ? "saved" : "fresh";
    } finally {
      busy = false;
    }
  }

  async function save() {
    if (busy || marked) return;
    attempted = true;
    if (!dirty && groupId !== null) return;
    if (!nameCheck.ok || empty) return;
    const body = all ? { name: nameCheck.value, all: true } : { name: nameCheck.value, networks, devices };
    const close = onclose;
    const done = await run(() => api.saveGroup(groupId, body));
    if (done === "failed") return;
    // The form follows the model again only once the new one is here: a stale
    // form saved again would undo this draft.
    if (done === "fresh") dirty = false;
    if (groupId === null) close();
  }

  function cancel() {
    error = null;
    attempted = false;
    // The form is filled from the model again.
    dirty = false;
    if (groupId === null) onclose();
  }

  async function del() {
    deleting = false;
    // Taken now: read after the await, the prop could close a panel opened meanwhile.
    const close = onclose;
    if ((await run(() => api.remove("groups", groupId!), destinationTitles(model))) !== "failed") {
      dirty = false;
      close();
    }
  }

  function toggleNetwork(id: string, on: boolean) {
    networks = on ? [...networks, id] : networks.filter((n) => n !== id);
    dirty = true;
  }
  function toggleDevice(mac: string, on: boolean) {
    devices = on ? [...devices, mac] : devices.filter((d) => d !== mac);
    dirty = true;
  }
  // A request runs or a Confirm is up: the drawer stays as it is until it ends.
  reportHeld(() => busy || deleting);
</script>

{#if groupId !== null && !group}
  <p>{t("group.notFound")}</p>
{:else}
  {#if marked}
    <p class="draft">{t("common.draftDelete")}</p>
  {:else if entry?.draft}
    <p class="draft">{t("common.draftChanged")}</p>
  {/if}
  {#if affected.length}
    <p data-testid="affected">
      {t("common.usedInList", { where: inDestinations(affected.length), list: affected.map((a) => a.title).join("; ") })}
    </p>
  {/if}

  <!-- Enter in a field saves (the footer's button is outside the form). -->
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <form
    oninput={() => (dirty = true)}
    onkeydown={(e) => {
      if (e.key === "Enter" && !e.defaultPrevented && e.target instanceof HTMLInputElement && e.target.type !== "checkbox") {
        e.preventDefault();
        void save();
      }
    }}
    onsubmit={(e) => {
      e.preventDefault();
      void save();
    }}
  >
    <Section title={t("drawer.section.main")}>
      <Field label={t("common.name")} error={attempted && !nameCheck.ok ? nameCheck.error : null}>
        {#snippet children(id)}<Input {id} bind:value={name} disabled={locked} invalid={attempted && !nameCheck.ok} />{/snippet}
      </Field>
      <Checkbox bind:checked={all} label={t("model.allDevices")} disabled={locked} onchange={() => (dirty = true)} />
    </Section>

    {#if !all}
      <Section title={t("group.networks")}>
        <DeviceTree {model} {networks} {devices} disabled={locked} onnetwork={toggleNetwork} ondevice={toggleDevice} />
        {#if unknown.length}
          <span class="caption">{t("group.devices")}</span>
          {#each unknown as mac (mac)}
            <div class="row">
              <span>{mac}</span>
              <Button disabled={locked} onclick={() => ((devices = devices.filter((d) => d !== mac)), (dirty = true))}>{t("common.remove")}</Button>
            </div>
          {/each}
        {/if}
        {#if attempted && empty}<p class="error" role="alert">{t("group.needMember")}</p>{/if}
      </Section>
    {/if}
  </form>

  <DrawerFooter
    saving={busy}
    disabled={marked}
    error={error?.()}
    ondelete={groupId !== null && !marked ? () => (deleting = true) : undefined}
    onsave={save}
    oncancel={cancel}
  />
{/if}

{#if deleting && group}
  <Confirm
    title={t("drawer.deleteTitle", { name: group.name })}
    lines={[t("drawer.deleteDraft")]}
    confirmLabel={t("drawer.delete")}
    onconfirm={del}
    oncancel={() => (deleting = false)}
  />
{/if}

<style>
  form {
    display: contents;
  }
  p {
    margin: 0;
    font-size: var(--text-size-base);
  }
  .draft {
    color: var(--warning);
  }
  .error {
    color: var(--danger);
  }
  .caption {
    color: var(--muted);
    font-size: var(--text-size-sm);
  }
  .row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    font-size: var(--text-size-base);
    overflow-wrap: anywhere;
  }
</style>
