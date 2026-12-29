<script lang="ts">
  import type { Snippet } from "svelte";
  import Icon from "./Icon.svelte";

  interface Props {
    label: string;
    hint?: string;
    error?: string | null;
    /** Gets the id the label points at. */
    children: Snippet<[string]>;
  }
  let { label, hint, error = null, children }: Props = $props();

  const id = $props.id();
</script>

<div class="field">
  <div class="head">
    <label for={id}>{label}</label>
    {#if hint}<button type="button" class="hint" title={hint} aria-label={hint}><Icon name="info" size={15} /></button>{/if}
  </div>
  {@render children(id)}
  {#if error}<div class="error" role="alert">{error}</div>{/if}
</div>

<style>
  .field {
    display: flex;
    flex-direction: column;
    gap: 6px;
    min-width: 0;
  }
  .head {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  label {
    color: var(--muted);
    font-size: var(--text-size-sm);
  }
  /* 24 px to tap around a 15 px drawing; the margin keeps the label line as high as without it. */
  .hint {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 24px;
    height: 24px;
    margin: -4px;
    padding: 0;
    border: 0;
    background: transparent;
    color: var(--accent);
    cursor: help;
  }
  .hint:focus-visible {
    outline: 2px solid var(--focus);
    border-radius: 50%;
  }
  .error {
    color: var(--danger);
    font-size: var(--text-size-sm);
  }
</style>
