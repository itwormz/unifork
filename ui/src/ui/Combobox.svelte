<script module lang="ts">
  export interface ComboOption {
    value: string;
    label: string;
    /** Shown at the right of the row, e.g. an IP. */
    detail?: string;
    /** A second, smaller line, e.g. a MAC. */
    sub?: string;
    /** Always listed, above the rest, whatever the filter: e.g. «Automatic». */
    pinned?: boolean;
  }
</script>

<script lang="ts">
  // A select with a filter: one field that shows the choice while closed and
  // takes a search while open. The choice changes only on a pick, never on typing.
  import Icon from "./Icon.svelte";

  interface Props {
    value: string;
    id?: string;
    options: ComboOption[];
    /** Whether a not pinned option matches the typed text. */
    filter: (option: ComboOption, query: string) => boolean;
    placeholder?: string;
    /** The text of an empty list, for what was typed. */
    empty: (query: string) => string;
    onchange?: () => void;
  }
  let { value = $bindable(), id, options, filter, placeholder = "", empty, onchange }: Props = $props();

  const listId = $props.id();
  let open = $state(false);
  let query = $state("");
  let active = $state(0);
  let list = $state<HTMLUListElement>();

  const pinned = $derived(options.filter((o) => o.pinned));
  const shown = $derived([...pinned, ...options.filter((o) => !o.pinned && filter(o, query))]);
  const chosen = $derived(options.find((o) => o.value === value));
  const closedText = $derived(chosen ? (chosen.detail ? `${chosen.label} (${chosen.detail})` : chosen.label) : value);

  function show() {
    if (open) return;
    open = true;
    query = "";
    active = Math.max(0, shown.findIndex((o) => o.value === value));
  }
  function close() {
    open = false;
    query = "";
  }
  function choose(o: ComboOption) {
    close();
    if (o.value === value) return;
    value = o.value;
    onchange?.();
  }
  function typed(e: Event) {
    query = (e.currentTarget as HTMLInputElement).value;
    open = true;
    // The first match, not «Automatic»: Enter takes what was searched for,
    // and with no match Enter takes nothing.
    if (!query.trim()) active = 0;
    else active = shown.length > pinned.length ? pinned.length : -1;
  }
  function keydown(e: KeyboardEvent) {
    // A key of an IME composition, the Enter that confirms it among them,
    // belongs to the composed text. Older Safari sends that Enter with
    // keyCode 229 and isComposing off. An Escape that cancels a composition
    // closes no layer around the field either.
    if (e.isComposing || e.keyCode === 229) {
      if (e.key === "Escape") e.stopPropagation();
      return;
    }
    // Typing into the closed field starts a search instead of adding to the
    // shown choice: the character replaces the whole text.
    if (!open && e.key.length === 1 && !e.ctrlKey && !e.metaKey && !e.altKey) {
      (e.currentTarget as HTMLInputElement).select();
    }
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      if (!open) return show();
      const step = e.key === "ArrowDown" ? 1 : -1;
      active = Math.min(shown.length - 1, Math.max(0, active + step));
    } else if (e.key === "Enter") {
      e.preventDefault();
      if (open && shown[active]) choose(shown[active]);
      else show();
    } else if (e.key === "Escape" && open) {
      e.preventDefault();
      e.stopPropagation();
      close();
    } else if (e.key === "Tab") {
      close();
    }
  }
  function focusout(e: FocusEvent) {
    const to = e.relatedTarget as Node | null;
    if (!to || !(e.currentTarget as HTMLElement).contains(to)) close();
  }
  /** The label split around the typed text, to mark it. */
  function parts(label: string): [string, string, string] {
    const needle = query.trim().toLowerCase();
    const at = needle ? label.toLowerCase().indexOf(needle) : -1;
    if (at < 0) return [label, "", ""];
    return [label.slice(0, at), label.slice(at, at + needle.length), label.slice(at + needle.length)];
  }

  $effect(() => {
    if (open) list?.querySelector(`[data-index="${active}"]`)?.scrollIntoView?.({ block: "nearest" });
  });
</script>

<div class="wrap" onfocusout={focusout}>
  <input
    {id}
    type="text"
    role="combobox"
    autocomplete="off"
    spellcheck="false"
    aria-expanded={open}
    aria-controls={listId}
    aria-autocomplete="list"
    aria-activedescendant={open && shown[active] ? `${listId}-${active}` : undefined}
    placeholder={open ? placeholder : ""}
    value={open ? query : closedText}
    onclick={show}
    onpaste={(e) => !open && e.currentTarget.select()}
    oninput={typed}
    onkeydown={keydown}
  />
  <span class="arrow" class:open><Icon name="chevron" size={16} /></span>
  {#if open}
    <ul id={listId} role="listbox" bind:this={list}>
      {#each shown as o, i (o.value)}
        <!-- svelte-ignore a11y_click_events_have_key_events (the field takes the keys: aria-activedescendant) -->
        <li
          id={`${listId}-${i}`}
          data-index={i}
          role="option"
          aria-selected={o.value === value}
          class:active={i === active}
          class:first={i === pinned.length && i > 0}
          onmousedown={(e) => e.preventDefault()}
          onmousemove={() => (active = i)}
          onclick={() => choose(o)}
        >
          <span class="mark">{#if o.value === value}<Icon name="check" size={14} />{/if}</span>
          <span class="label">{#if o.pinned}{o.label}{:else}{@const [a, b, c] = parts(o.label)}{a}<b>{b}</b>{c}{/if}</span>
          {#if o.detail}<span class="detail">{o.detail}</span>{/if}
          {#if o.sub}<span class="sub">{o.sub}</span>{/if}
        </li>
      {/each}
      {#if shown.length === pinned.length && query.trim()}
        <li class="empty" class:first={pinned.length > 0} role="presentation">{empty(query.trim())}</li>
      {/if}
    </ul>
  {/if}
</div>

<style>
  .wrap {
    position: relative;
    display: block;
  }
  input {
    width: 100%;
    height: 32px;
    padding: 0 32px 0 8px;
    border: 1px solid transparent;
    border-radius: var(--radius-field);
    background: var(--field);
    color: var(--text);
    font: inherit;
    outline: none;
    cursor: pointer;
    text-overflow: ellipsis;
  }
  input:focus {
    background: var(--field-focus);
    border-color: var(--focus);
    cursor: text;
  }
  .arrow {
    position: absolute;
    right: 8px;
    top: 0;
    height: 32px;
    display: flex;
    align-items: center;
    color: var(--muted);
    pointer-events: none;
  }
  .arrow.open {
    transform: rotate(180deg);
  }
  ul {
    position: absolute;
    z-index: 20;
    left: 0;
    right: 0;
    top: 36px;
    max-height: 280px;
    overflow-y: auto;
    scrollbar-gutter: stable;
    margin: 0;
    padding: 4px;
    list-style: none;
    background: var(--card);
    border: 1px solid var(--line);
    border-radius: var(--radius-surface);
    box-shadow: var(--shadow-menu);
  }
  li[role="option"] {
    display: grid;
    grid-template-columns: 16px 1fr auto;
    column-gap: 6px;
    align-items: center;
    padding: 6px 8px;
    border-radius: var(--radius-item);
    cursor: pointer;
  }
  li.first {
    margin-top: 4px;
    border-top: 1px solid var(--line);
  }
  li.active {
    background: var(--field);
  }
  .mark {
    display: flex;
    color: var(--accent);
  }
  .label {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .label b {
    color: var(--accent);
    font-weight: 600;
  }
  .detail {
    color: var(--muted);
    font-variant-numeric: tabular-nums;
  }
  .sub {
    grid-column: 2 / 4;
    font-size: var(--text-size-xs);
    color: var(--muted);
    font-family: var(--mono, ui-monospace, monospace);
  }
  .empty {
    padding: 8px;
    color: var(--muted);
  }
</style>
