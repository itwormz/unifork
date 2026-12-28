<script lang="ts">
  import type { Snippet } from "svelte";

  interface Props {
    /** `link` in the link colour, underlined on hover; `inherit` reads as the line it sits in, such as a row that opens. */
    tone?: "link" | "inherit";
    /** Fills its line: content laid out in a row. */
    wide?: boolean;
    /** Part of a sentence: as high as its line, like a link in text. On its own a link is 24 px high to tap. */
    inline?: boolean;
    /** One line cut with an ellipsis; give it a `title` with the full text. */
    truncate?: boolean;
    /** For a row that shows more below it. */
    expanded?: boolean;
    title?: string;
    disabled?: boolean;
    onclick?: (e: MouseEvent) => void;
    children: Snippet;
  }
  let { tone = "link", wide = false, inline = false, truncate = false, expanded, title, disabled = false, onclick, children }: Props = $props();
</script>

<!-- An action that reads as text: it opens or shows something, it never leaves the page. -->
<button type="button" class={[tone, wide && "wide", inline && "inline", truncate && "truncate"]} aria-expanded={expanded} {title} {disabled} {onclick}>
  {@render children()}
</button>

<style>
  button {
    display: inline-flex;
    align-items: center;
    min-height: 24px;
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
  }
  .inline {
    display: inline;
    min-height: 0;
  }
  .truncate {
    display: block;
    line-height: 24px;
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
