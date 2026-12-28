<script lang="ts">
  import type { Snippet } from "svelte";
  import { t } from "../lib/i18n";
  import { modals } from "../lib/shell/modals";
  import Icon from "./Icon.svelte";
  import Tabs from "./Tabs.svelte";

  interface Props {
    title: string;
    subtitle?: string;
    tabs?: { id: string; label: string }[];
    tab?: string;
    ontab?: (id: string) => void;
    onclose: () => void;
    /** A request runs or a Confirm is up: ✕ and Escape leave the drawer as it is. */
    held?: boolean;
    /** The slot is shrinking over it: nothing here reacts any more. */
    closing?: boolean;
    children: Snippet;
    footer?: Snippet;
  }
  let { title, subtitle, tabs, tab, ontab, onclose, held = false, closing = false, children, footer }: Props = $props();

  // Opened: the focus moves in (the heading), so the keyboard works the drawer at once.
  let heading = $state<HTMLElement>();
  $effect(() => heading?.focus());

  /** Escape closes the drawer: a drag on the map takes it first and marks it handled; a Confirm, the user menu and the rail overlay count in `modals` and get the key before the drawer. */
  function onkeydown(e: KeyboardEvent) {
    if (e.key !== "Escape" || closing || modals.open > 0 || e.defaultPrevented) return;
    e.preventDefault();
    // Held, the outcome of the request must stay: Escape is swallowed, and the map does not deselect either.
    if (!held) onclose();
  }
</script>

<svelte:window onkeydowncapture={onkeydown} />

<aside aria-label={title}>
  <header>
    <div class="titles">
      <h2 {title} tabindex="-1" bind:this={heading}>{title}</h2>
      {#if subtitle}<p class="subtitle" title={subtitle}>{subtitle}</p>{/if}
    </div>
    <button type="button" class="close" aria-label={t("common.close")} disabled={held} onclick={onclose}><Icon name="close" /></button>
  </header>
  {#if tabs && tab && ontab}
    <Tabs {tabs} active={tab} label={t("drawer.tabs")} onchange={ontab} idBase="drawer" />
    <div class="body" role="tabpanel" id="drawer-panel" aria-labelledby="drawer-tab-{tab}">{@render children()}</div>
  {:else}
    <div class="body">{@render children()}</div>
  {/if}
  {#if footer}<footer>{@render footer()}</footer>{/if}
</aside>

<style>
  aside {
    display: flex;
    flex-direction: column;
    width: 380px;
    max-width: 100%;
    height: 100%;
    background: var(--card);
    border-left: 1px solid var(--line);
  }
  @media (max-width: 900px) {
    aside {
      width: 100%;
      border-left: 0;
    }
  }
  header {
    display: flex;
    align-items: flex-start;
    gap: 12px;
    padding: 16px 16px 8px;
  }
  .titles {
    flex: 1;
    min-width: 0;
  }
  h2,
  .subtitle {
    margin: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  h2:focus {
    outline: none;
  }
  h2 {
    font-size: var(--text-size-lg);
    font-weight: 600;
  }
  .subtitle {
    margin-top: 2px;
    font-size: var(--text-size-sm);
    color: var(--muted);
  }
  .close {
    flex: none;
    display: inline-flex;
    padding: 4px;
    border: 0;
    border-radius: var(--radius-control);
    background: none;
    color: var(--muted);
    cursor: pointer;
  }
  .close:hover:not(:disabled) {
    color: var(--text);
  }
  .close:disabled {
    opacity: 0.5;
    cursor: default;
  }
  .close:focus-visible {
    outline: 2px solid var(--focus);
  }
  .body {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    scrollbar-gutter: stable;
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 16px;
    background: var(--page);
  }
  footer {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 12px 16px;
    border-top: 1px solid var(--line);
  }
</style>
