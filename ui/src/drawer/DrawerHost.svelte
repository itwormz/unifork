<script lang="ts">
  // The drawer with the content of its state: overview, settings and journal tabs, or a panel without tabs.
  import { setContext, tick, type Snippet } from "svelte";
  import * as realApi from "../lib/server/api";
  import { t } from "../lib/i18n";
  import RecentEvents from "../components/RecentEvents.svelte";
  import type { Model } from "../lib/server/types";
  import { FOOTER, type FooterHost } from "../lib/shell/held";
  import Button from "../ui/Button.svelte";
  import Drawer from "../ui/Drawer.svelte";
  import Changes from "./Changes.svelte";
  import DestinationSettings from "./DestinationSettings.svelte";
  import ExitSettings from "./ExitSettings.svelte";
  import GroupSettings from "./GroupSettings.svelte";
  import Overview from "./Overview.svelte";
  import VpnImport from "./VpnImport.svelte";
  import { subjectOf, subtitleOf, titleOf } from "./subject";
  import type { DrawerState, Tab } from "./state";

  interface Props {
    model: Model;
    shown: DrawerState;
    held: boolean;
    /** The drawer is closing: the slot shrinks over it. */
    closing?: boolean;
    api?: Pick<typeof realApi, "events" | "previewDestination" | "checkExitIp" | "saveRouting" | "revertGroup" | "revertDestination">;
    /** ✕ and Escape: the app asks about unsaved edits first. */
    onclose: () => void;
    /** The content closes itself (a delete or a save went through): no question. */
    onfinish: () => void;
    ontab: (tab: Tab) => Promise<void> | void;
    /** A «used in» row: open that object. */
    onopen: (key: string) => void;
    onchanged: () => Promise<boolean> | void;
  }
  let { model, shown, held, closing = false, api = realApi, onclose, onfinish, ontab, onopen, onchanged }: Props = $props();

  const subject = $derived(shown.kind === "object" ? subjectOf(model, shown.key) : null);
  const tabs: { id: Tab; label: () => string }[] = [
    { id: "overview", label: () => t("drawer.tab.overview") },
    { id: "settings", label: () => t("drawer.tab.settings") },
    { id: "journal", label: () => t("drawer.tab.journal") },
  ];

  const title = $derived.by(() => {
    if (shown.kind === "new") return t(shown.what === "group" ? "map.newGroup" : "map.newDestination");
    if (shown.kind === "vpn") return t("vpn.title");
    if (shown.kind === "queue") return t("queue.title");
    return subject ? titleOf(subject) : t("drawer.gone");
  });

  /** A tab change may be refused (unsaved edits): the focus the tabs moved goes back to the selected tab. */
  async function refocus(id: string) {
    await ontab(id as Tab);
    await tick();
    if (shown.kind === "object") document.getElementById(`drawer-tab-${shown.tab}`)?.focus();
  }

  // A form hands its footer (Delete, Cancel, Save; Create; Apply) to the drawer, which draws it below the scrolling body.
  let bar = $state.raw<Snippet | null>(null);
  /** The registration whose footer is shown; one form's snippet may be the same function as another's. */
  let shownBar: object | null = null;
  setContext<FooterHost>(FOOTER, (next) => {
    const registration = {};
    shownBar = registration;
    bar = next;
    return () => {
      if (shownBar !== registration) return;
      shownBar = null;
      bar = null;
    };
  });

  /** Grows after each change: the journal reads again. */
  let version = $state(0);
  const changed = async () => {
    const fresh = await onchanged();
    version++;
    return fresh !== false;
  };
</script>

{#snippet settingsBar()}{#if bar}{@render bar()}{/if}{/snippet}

{#if shown.kind === "object" && subject}
  <Drawer
    {title}
    subtitle={subtitleOf(subject)}
    tabs={tabs.map((x) => ({ id: x.id, label: x.label() }))}
    tab={shown.tab}
    ontab={refocus}
    {onclose}
    {held}
    {closing}
    footer={shown.tab === "settings" ? settingsBar : undefined}
  >
    {#if shown.tab === "overview"}
      <Overview {model} {subject} objectKey={shown.key} link={shown.link} {api} onchanged={changed} {onopen} />
    {:else if shown.tab === "journal"}
      <RecentEvents of={shown.key} {api} {model} {version} />
    {:else}
      {#key shown.key}
        {#if subject.kind === "destination"}
          <DestinationSettings {model} destinationId={subject.d.id} onchanged={changed} onclose={onfinish} />
        {:else if subject.kind === "group"}
          <GroupSettings {model} groupId={subject.g.id} onchanged={changed} onclose={onfinish} />
        {:else}
          <ExitSettings {model} exitId={subject.exit.id} onchanged={changed} onclose={onfinish} />
        {/if}
      {/key}
    {/if}
  </Drawer>
{:else if shown.kind === "object"}
  <Drawer {title} {onclose} {held} {closing}>
    {#snippet children()}{/snippet}
    {#snippet footer()}<Button onclick={onfinish}>{t("common.close")}</Button>{/snippet}
  </Drawer>
{:else}
  <Drawer {title} {onclose} {held} {closing} footer={settingsBar}>
    {#if shown.kind === "new" && shown.what === "group"}
      <GroupSettings {model} groupId={null} onchanged={changed} onclose={onfinish} />
    {:else if shown.kind === "new"}
      <DestinationSettings {model} destinationId={null} onchanged={changed} onclose={onfinish} />
    {:else if shown.kind === "vpn"}
      <VpnImport {model} onchanged={changed} onclose={onfinish} />
    {:else}
      <Changes {model} onchanged={changed} />
    {/if}
  </Drawer>
{/if}
