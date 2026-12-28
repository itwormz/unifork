<script lang="ts">
  // The «Overview» tab of a destination: its main facts, and the links edited at once —
  // who and through what save like on the map (no «Save» button here).
  import * as realApi from "../lib/server/api";
  import { lang, t } from "../lib/i18n";
  import { reordered, withLink, withoutLink, type Connection } from "../lib/model/links";
  import { current, exitTitle, inertReason } from "../lib/model/model";
  import { saveRoutingEdit } from "../lib/model/routing";
  import { lockReason, routingLock } from "../lib/model/savelock.svelte";
  import type { Destination, DestinationEntry, Exit, Model, RoutingBody } from "../lib/server/types";
  import Button from "../ui/Button.svelte";
  import Icon from "../ui/Icon.svelte";
  import KeyValue from "../ui/KeyValue.svelte";
  import OrderedList from "../ui/OrderedList.svelte";
  import Section from "../ui/Section.svelte";
  import Select from "../ui/Select.svelte";
  import AddressList from "./AddressList.svelte";
  import DnsNow from "./DnsNow.svelte";
  import HandEditNotice from "./HandEditNotice.svelte";
  import OverlapNotice from "./OverlapNotice.svelte";
  import { overlapsOf } from "../lib/model/overlaps";

  interface Props {
    model: Model;
    entry: DestinationEntry;
    d: Destination;
    /** The link that was clicked on the map: its row is highlighted. */
    link?: Connection;
    api?: Pick<typeof realApi, "previewDestination" | "saveRouting" | "revertDestination">;
    /** The model changed on the server: read it again. */
    onchanged: () => Promise<boolean> | void;
    /** Open another object: the other side of an overlap. */
    onopen?: (key: string) => void;
  }
  let { model, entry, d, link, api = realApi, onchanged, onopen }: Props = $props();

  const groupName = (id: number) => model.groups.map(current).find((g) => g?.id === id)?.name ?? t("common.number", { id });
  const exitOf = (id: string) => model.exits.find((e) => e.id === id);
  const exitName = (id: string) => {
    const e = exitOf(id);
    return e ? exitTitle(e) : id;
  };
  const wan = (id: string) => exitOf(id)?.kind === "Wan";
  const several = $derived(d.exits.length >= 2);
  const source = $derived(d.kind === "List" ? (d.list_url ? [d.list_url] : null) : d.domains.length ? d.domains : null);
  const updated = $derived(entry.freshness?.last_success ?? null);
  const on = (yes: boolean) => t(yes ? "bottom.on" : "bottom.off");
  const stateText = $derived(
    entry.draft === "Delete" ? t("common.draftDelete") : entry.draft ? t("common.draftChanged") : t("drawer.applied"),
  );
  const inert = $derived(inertReason(entry));

  /** The destination cannot be linked at all: a router rule, or marked for deletion. */
  const frozen = $derived(entry.draft === "Delete" || d.read_only !== null);
  const disabled = $derived(frozen || routingLock.busy || routingLock.stale);

  const groupChoices = $derived(
    model.groups.flatMap((g) => {
      const body = current(g);
      return body && !d.groups.includes(body.id) ? [{ value: String(body.id), label: body.name }] : [];
    }),
  );
  /** A WAN only as the single exit; no VPN beside a WAN (the same rules as on the map). */
  const exitChoices = $derived(
    model.exits.flatMap((e: Exit) => {
      if (d.exits.includes(e.id)) return [];
      if (e.kind === "Wan" ? d.exits.length > 0 : d.exits.some(wan)) return [];
      return [{ value: e.id, label: exitTitle(e) }];
    }),
  );
  const status = (id: string) => {
    const s = exitOf(id)?.status;
    return s === "Connected" ? "ok" : s === "Disconnected" ? "down" : "off";
  };

  let error = $state<string | null>(null);
  let revertBusy = $state(false);
  let revertError = $state<string | null>(null);

  /** Drops this destination's draft: the applied value comes back, a marked delete is un-marked. */
  async function revert() {
    if (revertBusy) return;
    revertBusy = true;
    revertError = null;
    try {
      await api.revertDestination(d.id);
      await onchanged();
    } catch (e) {
      revertError = realApi.errorText(e);
    } finally {
      revertBusy = false;
    }
  }

  /** One edit at a time, through the shared save: the lock, the error text and the re-read are the map's. */
  async function edit(make: (b: RoutingBody) => RoutingBody | null) {
    if (disabled) return;
    error = null;
    const r = await saveRoutingEdit(entry, make, { api, changed: onchanged });
    if (r.error) error = r.error;
  }
  /** A Select that adds and falls back to its placeholder; the placeholder choice adds nothing. */
  const picked = (fn: (value: string) => void) => (e: Event) => {
    const select = e.currentTarget as HTMLSelectElement;
    if (select.value) fn(select.value);
    select.value = "";
  };
  const addGroup = (value: string) => edit((b) => withLink(b, { destination: d.id, group: Number(value) }));
  const removeGroup = (id: number) => edit((b) => withoutLink(b, { destination: d.id, group: id }));
  const addExit = (value: string) => edit((b) => withLink(b, { destination: d.id, exit: value }));
  const removeExit = (id: string) => edit((b) => withoutLink(b, { destination: d.id, exit: id }));
  const moveExit = (from: number, to: number) => edit((b) => reordered(b, b.exits[from], to));
</script>

{#if d.read_only}<p class="hint">{t("dest.readOnly", { reason: d.read_only })}</p>{/if}
<!-- What waits for a choice first, then what only informs. -->
{#if entry.hand_edit}
  <!-- The edit is of the applied rule: Restore writes what the applied source tracks, a draft aside. -->
  <HandEditNotice d={entry.applied ?? d} edit={entry.hand_edit} compact={overlapsOf(model, d.id).length > 0} {onchanged} />
{/if}
{#each overlapsOf(model, d.id) as overlap (`${overlap.a}:${overlap.b}`)}
  <OverlapNotice {model} {overlap} id={d.id} {onopen} />
{/each}
<Section>
  <KeyValue label={t("common.type")} value={t(`dest.kind.${d.kind}`)} />
  {#if source}<KeyValue label={t("bottom.source")} items={source} />{/if}
  <KeyValue label={t("bottom.addresses")} value={String(entry.addresses.length)} />
  {#if updated !== null}
    <KeyValue label={t("bottom.updatedAt")} value={new Date(updated * 1000).toLocaleString(lang.current)} />
  {/if}
  <KeyValue label={t("routing.enabled")} value={on(d.enabled)} />
  <KeyValue label={t("drawer.killSwitch")} value={on(d.kill_switch)} />
  <KeyValue label={t("drawer.state")} value={stateText} />
  {#if inert}
    <p class="warning" role="status">{t(inert === "noGroups" ? "dest.inert.noGroups" : "dest.inert.noExits")}</p>
    {#if entry.rule_id !== null}<p class="warning" role="status">{t("dest.inert.ruleDelete")}</p>{/if}
  {/if}
  {#if entry.draft !== null && d.read_only === null}
    <Button busy={revertBusy} disabled={revertBusy} onclick={revert}>
      {entry.draft === "Delete" ? t("drawer.keep") : t("drawer.revert")}
    </Button>
    <!-- The line is always there while the button is: its height is reserved, nothing jumps. -->
    <p class="error revert-error" role="alert">{revertError ?? ""}</p>
  {/if}
</Section>

{#if d.kind === "Domains" || d.kind === "List" || entry.applied_addresses.length > 0}
  <AddressList {entry} dest={d} />
{/if}

{#if d.kind === "Domains"}
  <Section><DnsNow {entry} dest={d} {api} /></Section>
{/if}

{#if error}<p class="error" role="alert">{error}</p>{/if}
{#if disabled && !frozen}<p class="hint" data-testid="lock-reason" role="status">{lockReason()}</p>{/if}

<Section title={t("map.who")}>
  {#if d.groups.length === 0}<p class="hint">—</p>{/if}
  {#each d.groups as id (id)}
    <div class="row">
      <span class="name" class:highlight={link?.group === id} title={groupName(id)}>{groupName(id)}</span>
      <button type="button" class="icon" aria-label={t("links.removeLink", { name: groupName(id) })} title={t("kit.remove")} disabled={disabled} onclick={() => removeGroup(id)}>
        <Icon name="close" size={16} />
      </button>
    </div>
  {/each}
  {#if groupChoices.length}
    <Select value="" label={t("links.addGroup")} options={[{ value: "", label: t("links.addGroup") }, ...groupChoices]} {disabled} onchange={picked(addGroup)} />
  {/if}
</Section>

<Section title={t("links.viaOrdered")}>
  {#if d.exits.length === 0}<p class="hint">{t("routing.noExits")}</p>{/if}
  <OrderedList
    label={t("links.viaOrdered")}
    items={d.exits.map((id) => ({
      key: id,
      label: exitName(id),
      marker: id === entry.active_exit ? t("routing.now") : undefined,
      status: status(id),
      highlight: link?.exit === id,
    }))}
    {disabled}
    onmove={moveExit}
    onremove={removeExit}
  />
  {#if exitChoices.length}
    <Select value="" label={t("links.addExit")} options={[{ value: "", label: t("links.addExit") }, ...exitChoices]} {disabled} onchange={picked(addExit)} />
  {/if}
  {#if several}<p class="hint">{t("routing.failoverNote")}</p>{/if}
</Section>

<style>
  p {
    margin: 0;
    font-size: var(--text-size-base);
  }
  .hint {
    color: var(--muted);
    font-size: var(--text-size-sm);
  }
  .error {
    color: var(--danger);
  }
  .warning {
    color: var(--warning);
  }
  .revert-error {
    min-height: 1.2em;
  }
  .row {
    display: flex;
    align-items: center;
    gap: 8px;
    height: 32px;
    padding: 0 8px;
    border-radius: var(--radius-item);
    background: var(--field);
  }
  .name {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: var(--text-size-base);
  }
  .name.highlight {
    color: var(--focus);
  }
  .icon {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    flex: none;
    width: 32px;
    height: 32px;
    margin: -8px -8px -8px 0;
    padding: 0;
    border: 0;
    border-radius: var(--radius-inner);
    background: transparent;
    color: var(--muted);
    cursor: pointer;
  }
  .icon:hover:not(:disabled) {
    color: var(--text);
  }
  .icon:focus-visible {
    outline: 2px solid var(--focus);
  }
  .icon:disabled {
    opacity: 0.35;
    cursor: default;
  }
</style>
