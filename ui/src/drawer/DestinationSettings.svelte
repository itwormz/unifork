<script lang="ts">
  // The «Settings» tab of a destination: its own fields, the rule's switches, the address versions.
  // One «Save» writes the fields; the switches go into the routing body with the links left as they
  // are (S4); nothing goes to the router before «Apply». Who and through what are edited on the
  // map and in the Overview.
  import { trackDirty } from "../lib/shell/guard.svelte";
  import { reportHeld } from "../lib/shell/held.svelte";
  import * as realApi from "../lib/server/api";
  import { addressText, buildBody, formatPorts, inUseText, isDynamic, serverFieldError, storedList, type Field as FieldName } from "../lib/forms/destination";
  import { t, plural, words, type Wording } from "../lib/i18n";
  import { current, destinationTitles } from "../lib/model/model";
  import { lockReason, routingLock } from "../lib/model/savelock.svelte";
  import type { AddressEntry, DestinationKind, Model } from "../lib/server/types";
  import Checkbox from "../ui/Checkbox.svelte";
  import Confirm from "../components/Confirm.svelte";
  import DomainCheck from "../components/DomainCheck.svelte";
  import DestinationPreview from "../components/DestinationPreview.svelte";
  import DestinationSource from "../components/DestinationSource.svelte";
  import DestinationVersions from "../components/DestinationVersions.svelte";
  import Field from "../ui/Field.svelte";
  import Input from "../ui/Input.svelte";
  import Section from "../ui/Section.svelte";
  import Select from "../ui/Select.svelte";
  import DrawerFooter from "./DrawerFooter.svelte";

  type VersionCalls = "refreshDestination" | "destinationVersions" | "destinationVersion" | "acceptVersion";
  interface Props {
    model: Model;
    /** The destination to edit; `null` opens the form for a new one. */
    destinationId: number | null;
    api?: Pick<typeof realApi, "saveDestination" | "saveRouting" | "remove" | "previewDestination" | VersionCalls>;
    /** An action succeeded: re-read the model; `false` when the re-read failed. */
    onchanged: () => Promise<boolean> | void;
    onclose: () => void;
  }
  let { model, destinationId, api = realApi, onchanged, onclose }: Props = $props();

  const entry = $derived(
    destinationId === null ? undefined : model.destinations.find((s) => current(s)?.id === destinationId),
  );
  const dest = $derived(entry ? current(entry) : null);

  const KINDS: DestinationKind[] = ["Domains", "RouterDomains", "Addresses", "List", "Everything"];
  const kinds = $derived(KINDS.map((kind) => ({ value: kind, label: t(`dest.kind.${kind}`) })));

  let name = $state("");
  let kind = $state<DestinationKind>("Domains");
  let domainsText = $state("");
  let addressesText = $state("");
  let portsText = $state("");
  let internal = $state(false);
  let listUrl = $state("");
  let resolversText = $state("");
  let removed = $state<string[]>([]);
  let understood = $state(false);
  let enabled = $state(true);
  let killSwitch = $state(false);
  /** Any edit since the form was filled from the model; the form is unsaved until a save or a cancel. */
  let dirty = $state(false);
  /** Which parts the next save writes: the fields, and the switches through the routing body. */
  let fieldsTouched = $state(false);
  let ruleTouched = $state(false);
  // Unsaved edits: leaving the drawer asks first (S2); the mark goes when the form does.
  trackDirty(() => dirty);

  /** A new destination whose fields went in, though its links failed: the retry updates it, not creates another. */
  let createdId = $state<number | null>(null);

  /** Stored entries: manual and imported. Resolved addresses are not among them. */
  const stored = $derived<AddressEntry[]>(entry?.addresses ?? []);
  const listed = $derived(storedList(kind, stored));

  // Follow the model until the operator starts editing; a poll never wipes the form (S5).
  $effect(() => {
    if (dirty || !dest) return;
    name = dest.name;
    kind = dest.kind;
    domainsText = dest.domains.join("\n");
    addressesText = stored.filter((a) => a.origin === "Manual").map((a) => addressText(a.value)).join("\n");
    portsText = formatPorts(dest.ports);
    internal = dest.internal;
    listUrl = dest.list_url ?? "";
    resolversText = dest.resolvers.join("\n");
    removed = [];
    understood = false;
    enabled = dest.enabled;
    killSwitch = dest.kill_switch;
    fieldsTouched = false;
    ruleTouched = false;
  });

  let error = $state<Wording | null>(null);
  /** The versions block shows its Confirm. */
  let confirming = $state(false);
  let deleting = $state(false);
  /** The server's refusal of the last save that names a field. */
  let refused = $state<unknown>(null);
  const fieldErrors = $derived.by((): Partial<Record<FieldName, string>> => {
    const known = serverFieldError(refused);
    return known ? { [known.field]: known.text } : {};
  });
  /** The errors the list link and own DNS got when a preview was asked. */
  let urlError = $state<string | null>(null);
  let dnsError = $state<string | null>(null);
  let attempted = $state(false);
  let busy = $state(false);
  const readOnly = $derived(dest?.read_only ?? null);
  /** The exits as they are on the server: with two or more, Kill Switch is always on. */
  const exitsCount = $derived(dest?.exits.length ?? 0);
  const marked = $derived(entry?.draft === "Delete");
  const frozen = $derived(marked || readOnly !== null);
  const locked = $derived(busy || frozen);
  const needsAck = $derived(kind === "Everything" && dest?.kind !== "Everything");
  /** How many addresses the router rule holds now, for the «Domains» hint. */
  const inRule = $derived(entry?.applied_addresses.length ?? 0);

  const built = $derived(
    buildBody(
      { name, kind, domainsText, addressesText, portsText, internal, listUrl, resolversText, removed },
      stored,
      dest?.resolvers ?? [],
    ),
  );
  const shown = $derived<Partial<Record<FieldName, string>>>(attempted ? { ...built.errors, ...fieldErrors } : fieldErrors);

  const touchFields = () => {
    fieldsTouched = true;
    dirty = true;
  };
  const touchRule = () => {
    ruleTouched = true;
    dirty = true;
  };

  async function save() {
    if (busy || frozen) return;
    attempted = true;
    error = null;
    refused = null;
    const writeFields = destinationId === null && createdId === null ? true : fieldsTouched;
    const writeRule = ruleTouched;
    if (!writeFields && !writeRule) return;
    if (writeFields && (Object.keys(built.errors).length || !built.body || (needsAck && !understood))) return;
    const why = writeRule ? lockReason() : undefined;
    if (why) {
      error = () => why;
      return;
    }
    busy = true;
    const close = onclose;
    let wrote = false;
    let wroteRule = false;
    let ok = false;
    try {
      let id = destinationId ?? createdId;
      if (writeFields) {
        id = await api.saveDestination(id, built.body!);
        wrote = true;
        fieldsTouched = false;
        understood = false;
        if (destinationId === null) createdId = id;
      }
      if (writeRule && id !== null) {
        // The switches live in the routing body: the links go on unchanged.
        // One routing save at a time with the map, held until the model is read again.
        routingLock.busy = true;
        await api.saveRouting(id, { groups: dest?.groups ?? [], exits: dest?.exits ?? [], enabled, kill_switch: killSwitch });
        wrote = wroteRule = true;
        ruleTouched = false;
      }
      ok = true;
    } catch (e) {
      if (serverFieldError(e)) refused = e;
      else error = () => realApi.errorText(e);
    }
    try {
      // The form follows the model again only once the new one is here: a stale
      // form saved again would undo this draft.
      const fresh = wrote ? (await onchanged()) !== false : true;
      if (wroteRule && !fresh) routingLock.stale = true;
      if (ok && fresh) dirty = false;
      if (ok && destinationId === null) close();
    } finally {
      routingLock.busy = false;
      busy = false;
    }
  }

  function cancel() {
    error = null;
    refused = null;
    attempted = false;
    urlError = dnsError = null;
    createdId = null;
    // The form is filled from the model again.
    dirty = false;
    if (destinationId === null) onclose();
  }

  async function del() {
    deleting = false;
    if (busy) return;
    busy = true;
    error = null;
    // Taken now: read after the await, the prop could close a panel opened meanwhile.
    const close = onclose;
    try {
      await api.remove("destinations", destinationId!);
      await onchanged();
      dirty = false;
      close();
    } catch (e) {
      error = () => inUseText(e, destinationTitles(model)) ?? realApi.errorText(e);
    } finally {
      busy = false;
    }
  }

  /** Versions belong to the stored kind: a kind switched in the form has none yet. */
  const refreshable = $derived(destinationId !== null && !!dest && isDynamic(dest.kind));
  const canDelete = $derived(destinationId !== null && !!dest && !frozen);

  function enter(e: KeyboardEvent) {
    if (e.key !== "Enter" || e.defaultPrevented || !(e.target instanceof HTMLInputElement) || e.target.type === "checkbox") return;
    e.preventDefault();
    void save();
  }
  // A request runs or a Confirm is up: the drawer stays as it is until it ends.
  reportHeld(() => busy || confirming || deleting);
</script>

{#if destinationId !== null && !dest}
  <p>{t("dest.notFound")}</p>
{:else}
  {#if marked}
    <p class="draft">{t("common.draftDelete")}</p>
  {:else if entry?.draft}
    <p class="draft">{t("common.draftChanged")}</p>
  {/if}
  {#if readOnly}<p class="hint">{t("dest.readOnly", { reason: readOnly })}</p>{/if}

  <!-- Enter in a field saves (the footer's button is outside the form). -->
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <form
    oninput={touchFields}
    onchange={touchFields}
    onkeydown={enter}
    onsubmit={(e) => {
      e.preventDefault();
      void save();
    }}
  >
    <Section title={t("drawer.section.main")}>
      <Field label={t("common.name")} error={shown.name}>
        {#snippet children(id)}<Input {id} bind:value={name} disabled={locked} invalid={!!shown.name} />{/snippet}
      </Field>
      <Field label={t("common.type")}>
        {#snippet children(id)}
          <Select
            {id}
            bind:value={kind}
            options={kinds}
            disabled={locked}
            onchange={() => {
              understood = false;
              touchFields();
            }}
          />
        {/snippet}
      </Field>

      <DestinationSource
        {kind}
        {locked}
        {shown}
        {listed}
        {needsAck}
        {api}
        bind:understood
        bind:domainsText
        bind:addressesText
        bind:listUrl
        bind:resolversText
        bind:internal
        bind:removed
        bind:urlError
        bind:dnsError
        ondirty={touchFields}
      />

      {#if kind === "Domains" && dest?.kind === "Domains"}
        <p class="hint">{t("dest.inRule", { n: inRule, word: plural(inRule, words.address) })}</p>
      {/if}

      <Field label={t("dest.ports")} error={shown.ports}>
        {#snippet children(id)}
          <Input {id} bind:value={portsText} disabled={locked} placeholder={t("dest.portsHint")} invalid={!!shown.ports} />
        {/snippet}
      </Field>
    </Section>
  </form>

  <Section title={t("drawer.section.rule")}>
    <Checkbox bind:checked={enabled} label={t("routing.enabled")} disabled={locked || readOnly !== null} onchange={touchRule} />
    <Checkbox
      bind:checked={killSwitch}
      label={t("drawer.killSwitch")}
      disabled={locked || readOnly !== null || !model.capabilities.kill_switch}
      onchange={touchRule}
    />
    {#if !model.capabilities.kill_switch}
      <p class="hint">{t("routing.noKillSwitch")}</p>
    {:else if exitsCount >= 2 && !killSwitch}
      <p class="hint">{t("routing.killSwitchOff")}</p>
    {/if}
  </Section>

  {#if kind === "Domains"}<DomainCheck {domainsText} {resolversText} {internal} {api} />{/if}

  {#if kind === "List"}
    <Section title={t("dest.preview")}>
      <DestinationPreview
        {listUrl}
        {resolversText}
        {internal}
        {locked}
        maxAddresses={model.capabilities.max_addresses}
        {api}
        onrefused={(url, dns) => ((urlError = url), (dnsError = dns))}
      />
    </Section>
  {/if}

  {#if refreshable && entry && destinationId !== null}
    <Section>
      <DestinationVersions {model} {destinationId} freshness={entry.freshness} {api} bind:busy bind:confirming {locked} {onchanged} />
    </Section>
  {/if}

  <DrawerFooter
    saving={busy}
    disabled={frozen || (needsAck && !understood)}
    error={error?.()}
    ondelete={canDelete ? () => (deleting = true) : undefined}
    onsave={save}
    oncancel={cancel}
  />
{/if}

{#if deleting && dest}
  <Confirm
    title={t("drawer.deleteTitle", { name: dest.name })}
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
  .hint {
    color: var(--muted);
  }
</style>
