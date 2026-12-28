<script lang="ts">
  interface Props {
    value: string;
    id?: string;
    type?: "text" | "password" | "number" | "search";
    placeholder?: string;
    disabled?: boolean;
    inputmode?: "decimal" | "numeric" | "text";
    spellcheck?: boolean;
    invalid?: boolean;
    oninput?: (e: Event) => void;
    onblur?: (e: FocusEvent) => void;
    onkeydown?: (e: KeyboardEvent) => void;
  }
  let { value = $bindable(), id, type = "text", placeholder, disabled = false, inputmode, spellcheck, invalid = false, oninput, onblur, onkeydown }: Props = $props();
</script>

<input {id} {type} {placeholder} {disabled} {inputmode} {spellcheck} class:invalid aria-invalid={invalid || undefined} {value} oninput={(e) => { value = e.currentTarget.value; oninput?.(e); }} {onblur} {onkeydown} />

<style>
  input {
    width: 100%;
    height: 32px;
    padding: 0 8px;
    border: 1px solid transparent;
    border-radius: var(--radius-field);
    background: var(--field);
    color: var(--text);
    font: inherit;
    font-variant-numeric: tabular-nums;
    outline: none;
  }
  input::placeholder {
    color: var(--cb-off);
  }
  input:focus {
    background: var(--field-focus);
    border-color: var(--focus);
  }
  input.invalid {
    border-color: var(--danger);
  }
  input:disabled {
    opacity: 0.5;
  }
</style>
