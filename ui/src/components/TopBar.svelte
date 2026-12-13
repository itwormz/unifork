<script lang="ts">
  import type { Snippet } from "svelte";
  import { t } from "../lib/i18n";
  import * as realApi from "../lib/server/api";
  import Button from "../ui/Button.svelte";
  import Icon from "../ui/Icon.svelte";
  import StatusPill from "../ui/StatusPill.svelte";
  import { toast } from "../lib/shell/toast.svelte";
  import { divergedText } from "../lib/model/queue";
  import Confirm from "./Confirm.svelte";

  interface Props {
    title: string;
    extra?: Snippet;
    online: boolean;
    /** Seconds since the router was last read; `null` before the first read. */
    age: number | null;
    pending: number;
    onApply: () => void;
    /** Drafts were discarded: re-read the model. */
    ondiscard: () => void;
    /** Opens the rail on a narrow screen. */
    onmenu?: (button: HTMLButtonElement) => void;
    api?: Pick<typeof realApi, "discard">;
    /** Destination names by id, to name the ones a refused discard is about. */
    titles?: Record<number, string>;
  }
  let { title, extra, online, age, pending, onApply, ondiscard, onmenu, api = realApi, titles = {} }: Props = $props();
  /** A refusal that tells what to do next stays long enough to be read. */
  const EXPLAINED_MS = 15000;

  let confirming = $state(false);
  let busy = $state(false);

  async function discardNow() {
    confirming = false;
    if (busy) return;
    busy = true;
    try {
      await api.discard();
      ondiscard();
    } catch (e) {
      if (e instanceof realApi.ApiError && e.reason === "diverged") toast(divergedText(e.destinations ?? [], titles), EXPLAINED_MS);
      else toast(realApi.errorText(e));
    } finally {
      busy = false;
    }
  }
</script>

<header>
  {#if onmenu}
    <button type="button" class="menu" aria-label={t("top.menu")} title={t("top.menu")} onclick={(e) => onmenu(e.currentTarget)}><Icon name="menu" /></button>
  {/if}
  <h1 title={title}>{title}</h1>
  <StatusPill {online} {age} />
  <span class="grow"></span>
  {@render extra?.()}
  <div class="actions">
    <Button variant="secondary" disabled={pending === 0 || busy} onclick={() => (confirming = true)}>{t("top.discard")}</Button>
    <Button variant="primary" disabled={pending === 0} onclick={onApply}>{t("top.apply", { n: pending })}</Button>
  </div>
</header>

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
  /* One height, whatever the content. */
  header {
    display: flex;
    align-items: center;
    gap: 12px;
    height: 52px;
    padding: 0 16px;
    border-bottom: 1px solid var(--line);
  }
  h1 {
    margin: 0;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 15px;
    font-weight: 600;
  }
  .grow {
    flex: 1;
  }
  .actions {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .actions :global(button) {
    min-width: calc(14ch + 32px);
    font-variant-numeric: tabular-nums;
  }
  .menu {
    display: none;
    place-items: center;
    flex: none;
    width: 32px;
    height: 32px;
    padding: 0;
    border: 0;
    border-radius: 4px;
    background: transparent;
    color: var(--text);
    cursor: pointer;
  }
  @media (max-width: 900px) {
    header:has(:global(.spaghetti-chip)) {
      height: auto;
      min-height: 52px;
      flex-wrap: wrap;
      padding-block: 8px;
    }
    header :global(.spaghetti-chip) {
      order: 1;
    }
    .menu {
      display: grid;
    }
  }
</style>
