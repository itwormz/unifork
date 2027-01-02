<script lang="ts">
  interface Props {
    value: string;
    id?: string;
    rows?: number;
    disabled?: boolean;
    spellcheck?: boolean;
    invalid?: boolean;
    oninput?: (e: Event) => void;
    onblur?: (e: FocusEvent) => void;
  }
  let { value = $bindable(), id, rows = 4, disabled = false, spellcheck, invalid = false, oninput, onblur }: Props = $props();
</script>

<textarea {id} {rows} {disabled} {spellcheck} class={{ invalid }} aria-invalid={invalid || undefined} bind:value {oninput} {onblur}></textarea>

<style>
  textarea {
    width: 100%;
    padding: 6px 8px;
    border: 1px solid transparent;
    border-radius: var(--radius-area);
    background: var(--field);
    color: var(--text);
    font: inherit;
    resize: vertical;
    outline: none;
    scrollbar-gutter: stable;
  }
  textarea:focus {
    background: var(--field-focus);
    border-color: var(--focus);
  }
  textarea.invalid {
    border-color: var(--danger);
  }
  textarea:disabled {
    opacity: 0.5;
  }
</style>
