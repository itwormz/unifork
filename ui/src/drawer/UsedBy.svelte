<script lang="ts">
  // «Used in»: each destination that uses the object; a row opens that destination's drawer.
  import { t } from "../lib/i18n";
  import { objectTitle } from "../lib/model/model";
  import type { Model } from "../lib/server/types";
  import LinkButton from "../ui/LinkButton.svelte";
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
        {const name = $derived(objectTitle(model, key))}
        <li><LinkButton truncate title={name} onclick={() => onopen(key)}>{name}</LinkButton></li>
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
  .none {
    margin: 0;
    color: var(--muted);
  }
</style>
