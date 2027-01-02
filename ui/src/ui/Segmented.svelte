<script lang="ts">
  import type { Snippet } from "svelte";

  type Option = { value: string; label: string; title?: string };
  interface Props {
    value: string;
    /** `title` names the option for a screen reader and a tooltip when its label is short. */
    options: Option[];
    label: string;
    disabled?: boolean;
    /** The user picked another option (by click or arrow key). */
    onchange?: (value: string) => void;
    /** Draws an option; its label as text by default. */
    item?: Snippet<[Option]>;
  }
  let { value = $bindable(), options, label, disabled = false, onchange, item }: Props = $props();

  let group: HTMLDivElement;

  function key(e: KeyboardEvent) {
    const step = e.key === "ArrowRight" ? 1 : e.key === "ArrowLeft" ? -1 : 0;
    if (!step || disabled || !options.length) return;
    e.preventDefault();
    const at = Math.max(0, options.findIndex((o) => o.value === value));
    const next = (at + step + options.length) % options.length;
    value = options[next].value;
    onchange?.(value);
    group.querySelectorAll<HTMLElement>('[role="radio"]')[next]?.focus();
  }
</script>

<div class="seg" role="radiogroup" aria-label={label} bind:this={group}>
  {#each options as o (o.value)}
    <button
      type="button"
      role="radio"
      aria-checked={o.value === value}
      aria-label={o.title}
      title={o.title}
      tabindex={o.value === value ? 0 : -1}
      {disabled}
      class={{ on: o.value === value }}
      onclick={() => {
        if (value === o.value) return;
        value = o.value;
        onchange?.(value);
      }} onkeydown={key}>{#if item}{@render item(o)}{:else}{o.label}{/if}</button
    >
  {/each}
</div>

<style>
  .seg {
    display: inline-flex;
    align-self: flex-start;
    padding: 2px;
    border-radius: var(--radius-control);
    background: var(--seg);
  }
  button {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    height: 28px;
    padding: 0 12px;
    border: 0;
    border-radius: var(--radius-nested);
    background: transparent;
    color: var(--muted);
    font: inherit;
    white-space: nowrap;
    cursor: pointer;
  }
  button.on {
    background: var(--seg-on);
    color: var(--accent);
  }
  button:focus-visible {
    outline: 2px solid var(--focus);
  }
  button:disabled {
    opacity: 0.5;
    cursor: default;
  }
</style>
