<script lang="ts">
  interface Props {
    tabs: { id: string; label: string }[];
    active: string;
    label: string;
    onchange: (id: string) => void;
    /** Ties the tabs to their panel: tab `x` gets `<idBase>-tab-x` and `aria-controls="<idBase>-panel"`. */
    idBase?: string;
  }
  let { tabs, active, label, onchange, idBase }: Props = $props();

  let list: HTMLDivElement;

  const MOVES = ["ArrowRight", "ArrowLeft", "Home", "End"];

  /** Only the keys that move between tabs read the active one: Escape may have closed the panel the tabs belong to. */
  function key(e: KeyboardEvent) {
    if (!MOVES.includes(e.key) || !tabs.length) return;
    const at = Math.max(0, tabs.findIndex((x) => x.id === active));
    const next =
      e.key === "ArrowRight" ? (at + 1) % tabs.length : e.key === "ArrowLeft" ? (at - 1 + tabs.length) % tabs.length : e.key === "Home" ? 0 : tabs.length - 1;
    e.preventDefault();
    onchange(tabs[next].id);
    list.querySelectorAll<HTMLElement>('[role="tab"]')[next]?.focus();
  }
</script>

<div class="tabs" role="tablist" aria-label={label} bind:this={list}>
  {#each tabs as tab (tab.id)}
    <button type="button" role="tab" id={idBase && `${idBase}-tab-${tab.id}`} aria-controls={idBase && `${idBase}-panel`} aria-selected={tab.id === active} tabindex={tab.id === active ? 0 : -1} class={{ on: tab.id === active }} onclick={() => onchange(tab.id)} onkeydown={key}>
      {tab.label}
    </button>
  {/each}
</div>

<style>
  .tabs {
    display: flex;
    gap: 16px;
    padding: 0 16px;
    border-bottom: 1px solid var(--line);
  }
  button {
    padding: 8px 0;
    border: 0;
    border-bottom: 2px solid transparent;
    background: transparent;
    color: var(--muted);
    font: inherit;
    cursor: pointer;
  }
  button.on {
    color: var(--text);
    border-bottom-color: var(--accent);
  }
  button:focus-visible {
    outline: 2px solid var(--focus);
    outline-offset: -2px;
  }
</style>
