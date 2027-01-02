<script lang="ts">
  // The «Changes» panel: what «Apply» will send to the router, without tabs; «Apply» is in the footer.
  import { onMount } from "svelte";
  import * as realApi from "../lib/server/api";
  import { reportHeld } from "../lib/shell/held.svelte";
  import { plural, t, words, type Wording } from "../lib/i18n";
  import { destinationName, destinationTitles } from "../lib/model/model";
  import { overlapsOf, planLine } from "../lib/model/overlaps";
  import {
    actionText,
    canApply,
    confirmedIds,
    divergedText,
    objectId,
    planTitle,
    reasonText,
    resultTitle,
    summarize,
    summaryLines,
  } from "../lib/model/queue";
  import type { ApplyItemView, Model, PlanItemView } from "../lib/server/types";
  import Confirm from "../components/Confirm.svelte";
  import ItemResult from "../components/ItemResult.svelte";
  import Button from "../ui/Button.svelte";
  import Checkbox from "../ui/Checkbox.svelte";
  import Skeleton from "../ui/Skeleton.svelte";
  import FooterSlot from "./FooterSlot.svelte";

  interface Props {
    model: Model;
    api?: Pick<typeof realApi, "getPlan" | "apply" | "discard" | "revertGroup" | "revertDestination">;
    /** Drafts or rules changed: re-read the model. */
    onchanged: () => void;
  }
  let { model, api = realApi, onchanged }: Props = $props();

  /** About the height of one item, so the list does not jump when the plan arrives. */
  const SKELETON_ROW = 64;

  const titles = $derived(destinationTitles(model));

  let items = $state<PlanItemView[] | null>(null);
  /** Per-item outcome of the last apply; `null` before it. */
  let results = $state<ApplyItemView[] | null>(null);
  let checked = $state(new Set<string>());
  let busy = $state(false);
  let error = $state<Wording | null>(null);
  let confirming = $state(false);
  /** The apply request itself runs (a reload or a discard does not show on «Apply»). */
  let applying = $state(false);
  /** An apply was sent since the last plan read, whatever came back. */
  let used = $state(false);

  const summary = $derived(items ? summarize(items, checked) : null);
  const outcome = $derived(new Map((results ?? []).map((r) => [r.id, r])));
  // The server rebuilds the plan at apply time, so it may also run items
  // drafted elsewhere after this plan was read.
  const extra = $derived((results ?? []).filter((r) => !items?.some((i) => i.id === r.id)));
  const conflict = $derived(results?.some((r) => r.result === "conflict") ?? false);
  // An apply, even a failed request, may use up the plan the server showed:
  // the next one needs a fresh read.
  const applyEnabled = $derived(!busy && !used && items !== null && canApply(items, checked));

  async function run(action: () => Promise<void>) {
    if (busy) return;
    busy = true;
    error = null;
    try {
      await action();
    } catch (e) {
      const diverged = e instanceof realApi.ApiError && e.reason === "diverged";
      error = diverged ? () => divergedText(e.destinations ?? [], titles) : () => realApi.errorText(e);
    } finally {
      busy = false;
    }
  }

  const load = () =>
    run(async () => {
      results = null;
      checked = new Set();
      items = await api.getPlan();
      used = false;
    });

  const applyNow = () =>
    run(async () => {
      used = true;
      applying = true;
      try {
        results = await api.apply(confirmedIds(items ?? [], checked));
      } finally {
        applying = false;
        onchanged();
      }
    });

  function discardNow() {
    confirming = false;
    void run(async () => {
      await api.discard();
      onchanged();
      results = null;
      checked = new Set();
      items = await api.getPlan();
      used = false;
    });
  }

  /** Drops one object's draft, then reads the plan and the model again, like a discard does. */
  function revertNow(object: { kind: "group" | "destination"; id: number }) {
    void run(async () => {
      if (object.kind === "group") await api.revertGroup(object.id);
      else await api.revertDestination(object.id);
      onchanged();
      results = null;
      checked = new Set();
      items = await api.getPlan();
      used = false;
    });
  }

  function toggle(id: string, on: boolean) {
    const next = new Set(checked);
    if (on) next.add(id);
    else next.delete(id);
    checked = next;
  }

  reportHeld(() => busy || confirming);

  onMount(() => void load());
</script>

{#if error}<p class="error" role="alert">{error()}</p>{/if}

{#if items === null}
  {#if !error}<Skeleton rows={3} height={SKELETON_ROW} label={t("queue.reading")} />{/if}
{:else if items.length === 0}
  <p class="hint">{t("queue.empty")}</p>
{:else}
  {#if summary}
    <ul class="summary">
      {#each summaryLines(summary) as line}<li>{line}</li>{/each}
    </ul>
  {/if}
  <ul class="items">
    {#each items as it (it.id)}
      {const done = $derived(outcome.get(it.id))}
      {const title = $derived(planTitle(it, model))}
      {const object = $derived(objectId(it.id))}
      <li>
        <div class="head">
          <span class="action">{actionText(it.action)}</span>
          <span class="title">{title}</span>
          {#if object}
            <!-- Items of one object share the same revert: it drops that object's whole draft. -->
            <span class="revert">
              <Button
                variant="text"
                shrink
                ariaLabel={t("queue.revertAria", { name: title })}
                disabled={busy}
                title={t("queue.revertAria", { name: title })}
                onclick={() => revertNow(object)}
              >
                {t("queue.revert")}
              </Button>
            </span>
          {/if}
        </div>
        <!-- A delete is titled by its rule; other rule items name the rule under the destination. -->
        {#if it.rule_name && it.action !== "delete" && it.rule_name !== title}
          <div class="meta">{t("queue.ruleLine", { name: it.rule_name })}</div>
        {/if}
        {#if it.recreate}<div class="meta">{t("queue.recreate")}</div>{/if}
        <!-- A destination item is titled by its destination; a rule delete by the rule, so its destination is named too. -->
        {#each it.destinations.filter((d) => it.action === "delete" || it.id !== `destination:${d}`) as d}
          <div class="destination">{destinationName(d, titles)}</div>
        {/each}
        {#if it.addresses !== null}
          <div class="meta">{it.addresses} {plural(it.addresses, words.record)}</div>
        {/if}
        {#if it.kill_switch && it.action !== "delete"}
          <div class="meta">{t("queue.killSwitchNote")}</div>
        {/if}
        {#if object?.kind === "destination" && it.action !== "delete"}
          {#each overlapsOf(model, object.id) as overlap (`${overlap.a}:${overlap.b}`)}
            <div class="overlap">{planLine(model, overlap, object.id)}</div>
          {/each}
        {/if}
        {#if done}
          <ItemResult item={done} />
        {:else if it.needs_confirmation}
          <span class="badge">{t("queue.needsConfirmation")}</span>
          <Checkbox
            checked={checked.has(it.id)}
            label={t("queue.confirmDelete")}
            disabled={busy || used}
            onchange={(e) => toggle(it.id, (e.currentTarget as HTMLInputElement).checked)}
          />
        {:else if it.blocked}
          <div class="blocked">{reasonText(it.blocked, it.blocked_codes)}</div>
        {/if}
      </li>
    {/each}
  </ul>
{/if}

{#if extra.length}
  <section class="extra" aria-labelledby="queue-extra">
    <h3 id="queue-extra">{t("queue.alsoApplied")}</h3>
    <ul class="items">
      {#each extra as r (r.id)}
        <li>
          <span class="title">{resultTitle(r.id, model)}</span>
          <ItemResult item={r} />
        </li>
      {/each}
    </ul>
  </section>
{/if}

{#if conflict}<p class="warn">{t("queue.conflict")}</p>{/if}

<FooterSlot>
  <Button variant="danger" shrink title={t("queue.discard")} disabled={busy || model.pending === 0} onclick={() => (confirming = true)}>{t("queue.discard")}</Button>
  <span class="spacer"></span>
  {#if used || error}
    <Button variant="text" disabled={busy} onclick={load}>{t("queue.reload")}</Button>
  {/if}
  <Button variant="primary" busy={applying} disabled={!applyEnabled} onclick={applyNow}>{t("queue.apply")}</Button>
</FooterSlot>

{#if confirming}
  <Confirm
    title={t("queue.discardTitle")}
    lines={[t("queue.discardNote")]}
    confirmLabel={t("queue.discardConfirm")}
    onconfirm={discardNow}
    oncancel={() => (confirming = false)}
  />
{/if}

<style>
  p {
    margin: 0;
    font-size: var(--text-size-base);
  }
  ul {
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .extra {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  h3 {
    margin: 0;
    font-size: var(--text-size-base);
  }
  .summary {
    font-size: var(--text-size-base);
    font-weight: 600;
  }
  .items {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .items li {
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding: 12px 16px;
    background: var(--card);
    border-radius: var(--radius-surface);
    font-size: var(--text-size-base);
  }
  .head {
    display: flex;
    gap: 8px;
    align-items: baseline;
  }
  .action {
    flex: none;
    font-size: var(--text-size-sm);
    color: var(--muted);
  }
  .title {
    overflow-wrap: anywhere;
  }
  .revert {
    margin-left: auto;
    flex: none;
  }
  .destination,
  .meta {
    color: var(--muted);
    overflow-wrap: anywhere;
  }
  .badge,
  .blocked,
  .overlap,
  .warn {
    color: var(--warning);
  }
  .error {
    color: var(--danger);
  }
  .hint {
    color: var(--muted);
  }
  .spacer {
    flex: 1;
  }
</style>
