<script lang="ts">
  // An on/off setting that takes effect by itself, as a switch rather than a box to tick.
  interface Props {
    checked: boolean;
    label: string;
    disabled?: boolean;
    /** The id of a text that explains it, e.g. why it is off. */
    describedby?: string;
    onchange?: (e: Event) => void;
    /** For a switch the page asks the server about first: `preventDefault()` leaves it as it was. */
    onclick?: (e: MouseEvent) => void;
  }
  let { checked = $bindable(), label, disabled = false, describedby, onchange, onclick }: Props = $props();
</script>

<label>
  <input type="checkbox" role="switch" bind:checked {disabled} aria-describedby={describedby} {onchange} {onclick} />
  {label}
</label>

<style>
  /* The whole line takes the tap: the track alone is smaller than a finger. */
  label {
    display: flex;
    align-items: center;
    gap: 8px;
    width: fit-content;
    min-height: 24px;
    color: var(--text);
    cursor: pointer;
  }
  /* Off by its own prop or by a disabled fieldset around it. */
  label:has(input:disabled) {
    opacity: 0.5;
    cursor: default;
  }
  input {
    appearance: none;
    flex: none;
    width: 30px;
    height: 17px;
    margin: 0;
    border: 1px solid var(--muted);
    border-radius: var(--radius-switch);
    background: var(--seg);
    cursor: inherit;
  }
  input::before {
    content: "";
    display: block;
    width: 11px;
    height: 11px;
    margin: 2px;
    border-radius: 50%;
    background: var(--muted);
  }
  input:checked {
    background: var(--accent);
    border-color: var(--accent);
  }
  input:checked::before {
    translate: 13px;
    background: var(--on-accent);
  }
  input:focus-visible {
    outline: 2px solid var(--focus);
    outline-offset: 2px;
  }
</style>
