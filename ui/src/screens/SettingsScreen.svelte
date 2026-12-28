<script lang="ts">
  import { onMount } from "svelte";
  import * as realApi from "../lib/server/api";
  import { t, type Key, type Wording } from "../lib/i18n";
  import { SECTIONS, type Section as SectionName } from "../lib/shell/route.svelte";
  import type { Client, RefreshSettings, UpdateStatus } from "../lib/server/types";
  import SettingsData from "../components/SettingsData.svelte";
  import SettingsAbout from "../components/SettingsAbout.svelte";
  import SettingsDns from "../components/SettingsDns.svelte";
  import SettingsRefresh from "../components/SettingsRefresh.svelte";
  import SettingsRouter from "../components/SettingsRouter.svelte";
  import SettingsProfile from "../components/SettingsProfile.svelte";
  import Section from "../ui/Section.svelte";
  import Skeleton from "../ui/Skeleton.svelte";

  type Api = Pick<
    typeof realApi,
    "routerInfo" | "routerCheck" | "getRouterSettings" | "saveRouterSettings" | "refreshSettings" | "saveRefreshSettings" | "previewDestination" | "addressRefreshStatus" | "refreshAddressesNow"
  >;
  interface Props {
    section: SectionName;
    /** Devices the router knows, for the UniFork device choice. */
    clients?: Client[];
    /** Who is logged in; the profile shows it. */
    user?: string | null;
    api?: Api;
    updates?: UpdateStatus | null;
    onrestore?: () => void;
    onimport?: () => void;
    pendingCount?: number;
    onupdates?: (value: UpdateStatus) => void;
  }
  let { section, clients = [], user = null, api = realApi, updates, onupdates, onrestore, onimport, pendingCount = 0 }: Props = $props();

  // DNS resolvers and refresh timing are one record on the server: read once here, saved whole.
  let settings = $state<RefreshSettings | null>(null);
  let loadError = $state<Wording | null>(null);
  let busy = false;
  onMount(() => {
    api.refreshSettings().then(
      (s) => (settings = s),
      (e) => (loadError = () => realApi.errorText(e)),
    );
  });

  /** Saves the whole record; the caller shows a failure at its field. */
  async function save(next: RefreshSettings): Promise<void> {
    if (busy) return;
    busy = true;
    try {
      settings = await api.saveRefreshSettings(next);
    } finally {
      busy = false;
    }
  }
</script>

<div class="screen">
  <!-- Plain links: the address holds the section, and a dirty form is asked about before it changes (S2). -->
  <nav aria-label={t("settings.tabs")}>
    {#each SECTIONS as name (name)}
      <a href={`#/settings/${name}`} aria-current={section === name ? "page" : undefined}>{t(`settings.tab.${name}` as Key)}{#if name === "about" && updates?.available}<span class="badge">{t("about.new")}</span>{/if}
      </a>
    {/each}
  </nav>
  <div class="content">
    {#if section === "router"}
      <SettingsRouter {api} {clients} />
    {:else if section === "notifications"}
      <Section><p>{t("settings.notifications")}</p></Section>
    {:else if section === "profile"}
      <SettingsProfile {user} />
    {:else if section === "data"}
      <SettingsData {onrestore} {onimport} {pendingCount} />
    {:else if section === "about"}
      <SettingsAbout {updates} {onupdates} />
    {:else if loadError}
      <p class="error" role="alert">{loadError()}</p>
    {:else if !settings}
      <Skeleton rows={2} height={120} label={t("settings.loading")} />
    {:else if section === "dns"}
      <SettingsDns {settings} {api} onsave={save} />
    {:else}
      <SettingsRefresh {settings} {api} onsave={save} />
    {/if}
  </div>
</div>

<style>
  .screen {
    display: grid;
    grid-template-columns: 200px minmax(0, 640px);
    gap: 24px;
    align-items: start;
  }
  nav {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  a {
    display: flex;
    align-items: center;
    height: 32px;
    padding: 0 12px;
    border-radius: var(--radius-item);
    color: var(--text);
    text-decoration: none;
    white-space: nowrap;
  }
  .badge {
    margin-inline-start: 8px;
    padding: 1px 6px;
    border-radius: var(--radius-inner);
    font-size: var(--text-size-xs);
    color: var(--accent);
    background: var(--seg);
  }
  a:hover {
    background: var(--seg);
  }
  a[aria-current="page"] {
    background: var(--seg-on);
    color: var(--accent);
  }
  a:focus-visible {
    outline: 2px solid var(--focus);
    outline-offset: -2px;
  }
  .content {
    display: flex;
    flex-direction: column;
    gap: 16px;
    min-width: 0;
  }
  p {
    margin: 0;
  }
  .error {
    color: var(--danger);
  }
  /* The same 900 px as NARROW_PX in lib/board/drag.ts. */
  @media (max-width: 900px) {
    .screen {
      grid-template-columns: minmax(0, 1fr);
    }
    nav {
      flex-direction: row;
      overflow-x: auto;
      scrollbar-gutter: stable;
    }
  }
</style>
