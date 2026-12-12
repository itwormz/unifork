<script lang="ts">
  // A tab's footer buttons. In a drawer they are handed to the drawer's footer, which draws them below
  // the scrolling body; alone (a test, a plain page) they draw themselves.
  import { getContext, type Snippet } from "svelte";
  import { FOOTER, type FooterHost } from "../lib/shell/held";

  let { children }: { children: Snippet } = $props();

  const host = getContext<FooterHost | undefined>(FOOTER);
  $effect.pre(() => {
    if (!host) return;
    host(children);
    return () => host(null);
  });
</script>

{#if !host}<footer>{@render children()}</footer>{/if}

<style>
  footer {
    display: flex;
    align-items: center;
    gap: 8px;
  }
</style>
