<script lang="ts">
  // «Used in»: each destination that uses the object; a row opens that destination's drawer.
  import { t } from "../lib/i18n";
  import { objectTitle } from "../lib/model/model";
  import type { Model } from "../lib/server/types";
  import Section from "../ui/Section.svelte";

  interface Props {
    model: Model;
    /** Destination keys (`destination:3`), see `usedBy`. */
    keys: string[];
    onopen: (key: string) => void;
  }
  let { model, keys, onopen }: Props = $props();
</script>

<Section title={t("drawer.usedIn")}>
  {#if keys.length === 0}
    <p class="none">—</p>
  {:else}
    <ul>
      {#each keys as key (key)}
        {@const name = objectTitle(model, key)}
        <li><button type="button" title={name} onclick={() => onopen(key)}>{name}</button></li>
      {/each}
    </ul>
  {/if}
</Section>

<style>
  ul {
    display: flex;
    flex-direction: column;
    gap: 4px;
    margin: 0;
    padding: 0;
    list-style: none;
  }
  li {
    min-width: 0;
  }
  button {
    display: block;
    max-width: 100%;
    padding: 0;
    border: 0;
    background: none;
    color: var(--accent);
    font: inherit;
    text-align: left;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    cursor: pointer;
  }
  button:hover {
    text-decoration: underline;
  }
  button:focus-visible {
    outline: 2px solid var(--focus);
    outline-offset: 2px;
  }
  .none {
    margin: 0;
    color: var(--muted);
  }
</style>
