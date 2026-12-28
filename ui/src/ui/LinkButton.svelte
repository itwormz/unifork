<script lang="ts">
  import type { Snippet } from "svelte";

  interface Props {
    /** `link` in the link colour, underlined on hover; `inherit` reads as the line it sits in, such as a row that opens. */
    tone?: "link" | "inherit";
    /** Fills its line: content laid out in a row, at least 24 px to tap. */
    wide?: boolean;
    /** One line cut with an ellipsis; give it a `title` with the full text. */
    truncate?: boolean;
    /** For a row that shows more below it. */
    expanded?: boolean;
    title?: string;
    disabled?: boolean;
    onclick?: (e: MouseEvent) => void;
    children: Snippet;
  }
  let { tone = "link", wide = false, truncate = false, expanded, title, disabled = false, onclick, children }: Props = $props();
</script>

<!-- An action that reads as text: it opens or shows something, it never leaves the page. -->
<button type="button" class={[tone, wide && "wide", truncate && "truncate"]} aria-expanded={expanded} {title} {disabled} {onclick}>
  {@render children()}
</button>

<style>
  button {
    display: inline;
    padding: 0;
    border: 0;
    background: none;
    font: inherit;
    text-align: start;
    overflow-wrap: anywhere;
    cursor: pointer;
  }
  .link {
    color: var(--accent);
  }
  .link:hover:not(:disabled) {
    text-decoration: underline;
  }
  .inherit {
    color: inherit;
  }
  .wide {
    display: flex;
    align-items: center;
    gap: 6px;
    width: 100%;
    min-width: 0;
    min-height: 24px;
  }
  .truncate {
    display: block;
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  button:focus-visible {
    outline: 2px solid var(--focus);
    outline-offset: 2px;
  }
  button:disabled {
    cursor: default;
  }
</style>
