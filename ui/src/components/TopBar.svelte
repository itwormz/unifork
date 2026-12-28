<script lang="ts">
  import type { Snippet } from "svelte";
  import { t } from "../lib/i18n";
  import * as realApi from "../lib/server/api";
  import Button from "../ui/Button.svelte";
  import Icon from "../ui/Icon.svelte";
  import Popover from "../ui/Popover.svelte";
  import StatusPill from "../ui/StatusPill.svelte";
  import { modals } from "../lib/shell/modals";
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
    /** Objects waiting for the user's choice: hand edits on the router. */
    decisions?: { key: string; title: string }[];
    /** Opens an object of `decisions`. */
    onopen?: (key: string) => void;
  }
  let {
    title,
    extra,
    online,
    age,
    pending,
    onApply,
    ondiscard,
    onmenu,
    api = realApi,
    titles = {},
    decisions = [],
    onopen,
  }: Props = $props();
  let listOpen = $state(false);
  let toggle = $state<HTMLButtonElement>();
  // Open, the list sits above the drawer and takes Escape first.
  $effect(() => {
    if (!listOpen) return;
    modals.open++;
    return () => modals.open--;
  });
  /** Closes the list with the focus back on its button: the focused item goes with the list. */
  function closeList() {
    toggle?.focus();
    listOpen = false;
  }
  /** Escape closes the open list and only it: handled, the map under it keeps its selection and the drawer. */
  function escape(e: KeyboardEvent, close: () => void) {
    if (e.key !== "Escape" || !listOpen) return;
    e.preventDefault();
    close();
  }
  /** Focus leaving the list and its button closes it. */
  function leave(e: FocusEvent) {
    const box = e.currentTarget as HTMLElement;
    if (!box.contains(e.relatedTarget as Node | null)) listOpen = false;
  }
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
  {#if decisions.length > 0}
    <div class="decisions" onfocusout={leave}>
      <button
        type="button"
        class="need"
        bind:this={toggle}
        aria-expanded={listOpen}
        onclick={(e) => {
          // Safari leaves a clicked button unfocused: Escape would then reach the page, not the list.
          e.currentTarget.focus();
          listOpen = !listOpen;
        }}
        onkeydown={(e) => escape(e, () => (listOpen = false))}
        aria-label={t("top.decisions", { n: decisions.length })}
        title={t("top.decisions", { n: decisions.length })}
      >
        <Icon name="warning" size={14} /><span class="long">{t("top.decisions", { n: decisions.length })}</span><span
          class="short">{decisions.length}</span
        >
      </button>
      {#if listOpen && toggle}
        <Popover anchor={toggle} align="end">
        <ul class="list">
          {#each decisions as item (item.key)}
            <li>
              <button
                type="button"
                onclick={() => {
                  // The drawer opened now gives the focus back to the list's button.
                  closeList();
                  onopen?.(item.key);
                }}
                onkeydown={(e) => escape(e, closeList)}
              >
                <b>{item.title}</b><small>{t("top.decisionHandEdit")}</small>
              </button>
            </li>
          {/each}
        </ul>
        </Popover>
      {/if}
    </div>
  {/if}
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
    font-size: var(--text-size-lg);
    font-weight: 600;
  }
  .grow {
    flex: 1;
  }
  .decisions {
    flex: none;
  }
  .need {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    padding: 2px 8px;
    border: 0;
    border-radius: var(--radius-full);
    background: var(--warn-card);
    color: var(--warning);
    font: inherit;
    font-size: var(--text-size-sm);
    cursor: pointer;
  }
  .short {
    display: none;
  }
  .list {
    width: 300px;
    max-width: 100%;
    min-height: 0;
    overflow-y: auto;
    scrollbar-gutter: stable;
    margin: 0;
    padding: 6px;
    list-style: none;
  }
  .list button {
    display: block;
    width: 100%;
    padding: 6px 8px;
    border: 0;
    border-radius: var(--radius-item);
    background: none;
    color: var(--text);
    font: inherit;
    text-align: left;
    cursor: pointer;
  }
  .list button:hover,
  .list button:focus-visible {
    background: var(--field);
  }
  .list small {
    display: block;
    color: var(--muted);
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
    border-radius: var(--radius-control);
    background: transparent;
    color: var(--text);
    cursor: pointer;
  }
  @media (max-width: 900px) {
    /* What does not fit moves to a second row, whatever the language, and the title keeps its width. */
    header {
      height: auto;
      min-height: 52px;
      flex-wrap: wrap;
      row-gap: 8px;
      padding-block: 8px;
    }
    header :global(.spaghetti-chip) {
      order: 1;
    }
    .actions {
      margin-inline-start: auto;
    }
    .menu {
      display: grid;
    }
    /* A phone has room for the count only; the button's name and tooltip keep the words. */
    .need .long {
      display: none;
    }
    .need .short {
      display: inline;
    }
    /* The fixed width keeps the count from shifting the bar; a phone has no room for it. */
    .actions :global(button) {
      min-width: 0;
    }
  }
</style>
