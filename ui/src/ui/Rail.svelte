<script lang="ts">
  import { t } from "../lib/i18n";
  import type { Screen } from "../lib/shell/route.svelte";
  import Icon from "./Icon.svelte";

  interface Props {
    screen: Screen;
    updateAvailable?: boolean;
    onlogo?: () => void;
    spinning?: boolean;
    /** A link was followed. */
    onpick?: (screen: Screen) => void;
  }
  let { screen, updateAvailable = false, onpick, onlogo, spinning = false }: Props = $props();

  const settingsLabel = $derived(updateAvailable ? t("about.railUpdate") : t("rail.settings"));

  const TOP = [
    { id: "map", icon: "map" },
    { id: "journal", icon: "journal" },
  ] as const;
</script>

<nav aria-label={t("rail.label")}>
  <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions (hidden gesture; keyboard uses Konami) -->
  <img data-spaghetti={spinning || undefined} onclick={onlogo} src="/assets/brand/unifork/favicon.svg" alt="UniFork" width="28" height="28" />
  {#each TOP as item (item.id)}
    <a href="#/{item.id}" title={t(`rail.${item.id}`)} aria-label={t(`rail.${item.id}`)} aria-current={screen === item.id ? "page" : undefined} onclick={() => onpick?.(item.id)}>
      <Icon name={item.icon} />
    </a>
  {/each}
  <div class="bottom">
    <a href="#/settings" title={settingsLabel} aria-label={settingsLabel} aria-current={screen === "settings" ? "page" : undefined} onclick={() => onpick?.("settings")}>
      <Icon name="settings" />
      {#if updateAvailable}<span class="new" aria-hidden="true"></span>{/if}
    </a>
  </div>
</nav>

<style>
  nav {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 4px;
    width: 52px;
    height: 100%;
    padding: 12px 0;
    background: var(--rail);
    border-right: 1px solid var(--line);
  }
  img {
    margin-bottom: 12px;
  }
  @media (prefers-reduced-motion: no-preference) {
    img[data-spaghetti] { animation: spin 600ms; }
    @keyframes spin { to { transform: rotate(720deg); } }
  }
  a {
    position: relative;
    display: grid;
    place-items: center;
    width: 36px;
    height: 36px;
    border-radius: var(--radius-item);
    color: var(--muted);
  }
  .new {
    position: absolute;
    top: 5px;
    right: 5px;
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--accent);
  }
  a:hover {
    color: var(--text);
  }
  a[aria-current="page"] {
    background: var(--seg-on);
    color: var(--accent);
  }
  a:focus-visible {
    outline: 2px solid var(--focus);
    outline-offset: 1px;
  }
  .bottom {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 4px;
    margin-top: auto;
  }
</style>
