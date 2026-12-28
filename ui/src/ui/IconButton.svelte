<script lang="ts">
  import Icon, { type Name } from "./Icon.svelte";
  interface Props {
    icon: Name;
    /** What a screen reader reads. */
    label: string;
    /** The hover hint, when shorter than the label. */
    title?: string;
    /** 32 px on its own; 24 px beside a line of text, still big enough to tap. */
    size?: "md" | "sm";
    /** 20 in a full button, 16 in a small one; a full button in a row of 16 px icons takes 16. */
    iconSize?: 16 | 20;
    /** `muted` turns to the text colour on hover; `inherit` takes the colour of the line it sits in. */
    tone?: "muted" | "inherit";
    disabled?: boolean;
    onclick?: (e: MouseEvent & { currentTarget: HTMLButtonElement }) => void;
  }
  let { icon, label, title = label, size = "md", iconSize, tone = "muted", disabled = false, onclick }: Props = $props();
</script>

<button type="button" class={[size, tone]} aria-label={label} {title} {disabled} {onclick}>
  <Icon name={icon} size={iconSize ?? (size === "md" ? 20 : 16)} />
</button>

<style>
  button {
    display: inline-grid;
    place-items: center;
    flex: none;
    padding: 0;
    border: 0;
    border-radius: var(--radius-control);
    background: transparent;
    cursor: pointer;
  }
  .md {
    width: 32px;
    height: 32px;
  }
  .sm {
    width: 24px;
    height: 24px;
  }
  .muted {
    color: var(--muted);
  }
  .muted:hover:not(:disabled) {
    color: var(--text);
  }
  .inherit {
    color: inherit;
  }
  button:focus-visible {
    outline: 2px solid var(--focus);
  }
  button:disabled {
    opacity: 0.5;
    cursor: default;
  }
</style>
