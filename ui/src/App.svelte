<script lang="ts">
  import { setContext, tick, untrack } from "svelte";
  import { t } from "./lib/i18n";
  import { HELD } from "./lib/shell/held";
  import { modals } from "./lib/shell/modals";
  import { routingLock } from "./lib/model/savelock.svelte";
  import { getUpdateStatus, onStorageMissing, session } from "./lib/server/api";
  import { canLeave, guard, setAsker, setHeld } from "./lib/shell/guard.svelte";
  import { route, startRouting } from "./lib/shell/route.svelte";
  import { startPolling, type Poller } from "./lib/server/poll";
  import { destinationKey, destinationTitles } from "./lib/model/model";
  import { handEdits } from "./lib/model/handedits";
  import { narrow } from "./lib/board/drag";
  import type { Connection, Selection } from "./lib/model/links";
  import type { Model, UpdateStatus } from "./lib/server/types";
  import JournalScreen from "./screens/JournalScreen.svelte";
  import SettingsScreen from "./screens/SettingsScreen.svelte";
  import Rail from "./ui/Rail.svelte";
  import Skeleton from "./ui/Skeleton.svelte";
  import Toasts from "./ui/Toasts.svelte";
  import ConfirmDiscard from "./components/ConfirmDiscard.svelte";
  import MapView from "./components/Map.svelte";
  import DrawerHost from "./drawer/DrawerHost.svelte";
  import { identity, type DrawerState } from "./drawer/state";
  import { hasLink } from "./drawer/subject";
  import StatusLine from "./components/StatusLine.svelte";
  import { SpaghettiMode } from "./lib/shell/spaghetti.svelte";
  import SpaghettiChip from "./components/SpaghettiChip.svelte";
  import TopBar from "./components/TopBar.svelte";

  /** A little longer than the slot's 150 ms width transition. */
  const CLOSE_MS = 200;

  let model = $state<Model | null>(null);
  let updates = $state<UpdateStatus | null>(null);
  let updateRevision = 0;
  const acceptUpdates = (value: UpdateStatus) => {
    updateRevision++;
    updates = value;
  };
  let failed = $state(false);
  let age = $state<number | null>(null);
  let poller: Poller | undefined;

  /** Who is logged in; the user menu shows it. */
  let user = $state<string | null>(null);
  $effect(() => {
    session().then(
      (s) => (user = s.user),
      () => (user = null),
    );
  });

  // The address picks the screen; a dirty form is asked about before leaving (S1, S2).
  $effect(() => startRouting());
  let asking = $state<((yes: boolean) => void) | null>(null);
  setAsker(() => new Promise<boolean>((resolve) => (asking = (yes) => ((asking = null), resolve(yes)))));
  /** The rail is a column on a wide screen and an overlay on a narrow one. */
  let railOpen = $state(false);
  let railEl = $state<HTMLElement>();
  /** The menu button that opened the rail: the focus goes back to it. */
  let railReturn: HTMLElement | null = null;
  let railWasOpen = false;
  $effect(() => {
    if (railOpen) tick().then(() => railEl?.querySelector<HTMLElement>("a")?.focus());
    else if (railWasOpen) railReturn?.focus();
    railWasOpen = railOpen;
  });
  // The rail closes once the move is accepted, not when the link is pressed (a dirty form may refuse it).
  $effect(() => {
    void route.screen;
    railOpen = false;
  });
  // The open rail overlay is a layer over the drawer: Escape closes it first.
  $effect(() => {
    if (!railOpen) return;
    modals.open++;
    return () => modals.open--;
  });
  const spaghetti = new SpaghettiMode();
  $effect(() => {
    if (route.screen !== "map") spaghetti.reset();
  });

  const onkeydown = (e: KeyboardEvent) => {
    if (railOpen && e.key === "Escape" && !e.defaultPrevented) {
      e.preventDefault();
      railOpen = false;
    }
  };

  /** The one open drawer; `null` when closed. */
  let drawer = $state<DrawerState | null>(null);
  /**
   * What the slot draws: the open drawer, and after it closes the last one until the slot has shrunk (spec §9):
   * an empty slot must not show during the animation. The slot's `transitionend` ends it, or 200 ms.
   */
  let kept = $state<DrawerState | null>(null);
  $effect(() => {
    if (drawer) {
      kept = drawer;
      return;
    }
    if (!untrack(() => kept)) return;
    // A narrow screen has no animation: nothing to wait for.
    if (untrack(() => narrowScreen)) {
      kept = null;
      return;
    }
    const timer = setTimeout(() => (kept = null), CLOSE_MS);
    return () => clearTimeout(timer);
  });
  // A drawer belongs to the map: it goes when the screen changes (the guard has already agreed).
  // A held drawer (a request runs) stays over the new screen until it is released: its outcome would be lost.
  let closeWhenReleased = false;
  $effect(() => {
    void route.screen;
    if (untrack(() => held)) closeWhenReleased = true;
    else drawer = null;
  });
  $effect(() => {
    if (held || !closeWhenReleased) return;
    closeWhenReleased = false;
    if (route.screen !== "map") drawer = null;
  });

  // A held drawer (a request runs, a Confirm is up) keeps its place: its outcome would be lost.
  // Several holders may report at once: the app is held while any does.
  let holds = 0;
  let held = $state(false);
  setContext(HELD, (h: boolean) => {
    holds = Math.max(0, holds + (h ? 1 : -1));
    held = holds > 0;
  });
  $effect(() => setHeld(held));

  /** Moves the drawer to `next` (`null` closes it) unless it is held; unsaved edits are asked about first (S2). */
  async function go(next: DrawerState | null) {
    if (held) return;
    if (drawer && next && JSON.stringify(drawer) === JSON.stringify(next)) return;
    if (guard.dirty && !(await canLeave())) return;
    if (held) return;
    // The element that opened the drawer gets the focus back when it closes.
    if (!drawer && next) opener = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    drawer = next;
  }
  let opener: HTMLElement | null = null;
  let drawerWasOpen = false;
  $effect(() => {
    const isOpen = drawer !== null;
    if (!isOpen && drawerWasOpen && opener?.isConnected && opener !== document.body) opener.focus();
    if (!isOpen) opener = null;
    drawerWasOpen = isOpen;
  });
  // A link the model no longer has is not highlighted: it leaves the state.
  $effect(() => {
    if (model && drawer?.kind === "object" && drawer.link && !hasLink(model, drawer.link)) drawer = { ...drawer, link: undefined };
  });
  // On a narrow screen the drawer covers the screen: what is under it takes no focus or clicks.
  let narrowScreen = $state(narrow());

  /** What the map shows as selected comes from the drawer (S3). */
  const selected = $derived.by((): Selection | null => {
    if (drawer?.kind !== "object") return null;
    const link = drawer.link;
    return link ? { kind: "link", link } : { kind: "card", key: drawer.key };
  });
  const open = (key: string, tab: "overview" | "settings", link?: Connection) => go({ kind: "object", key, tab, link });

  /** A content that closes itself (a delete went through) closes its own drawer, never one opened since. */
  const closeOf = (which: DrawerState) => () => {
    if (drawer && identity(drawer) === identity(which)) drawer = null;
  };

  // U8: one banner however many edits hit the missing volume.
  let storageMissing = $state(false);
  $effect(() => onStorageMissing(() => (storageMissing = true)));

  /** Re-reads the model; `true` once it has arrived. */
  const refresh = () => poller?.refresh() ?? Promise.resolve(false);

  function afterRestore() {
    drawer = null;
    void refresh();
    const revision = ++updateRevision;
    void getUpdateStatus().then((value) => {
      if (revision === updateRevision) updates = value;
    }, () => {});
  }

  $effect(() => {
    let stopped = false;
    const readUpdates = () => {
      const revision = updateRevision;
      void getUpdateStatus().then((value) => {
        if (!stopped && revision === updateRevision) updates = value;
      }, () => {});
    };
    readUpdates();
    const updateTimer = setInterval(readUpdates, 60000);
    const current = startPolling(
      (next) => {
        model = next;
        routingLock.stale = false;
        failed = false;
        age = current.secondsSinceSuccess();
      },
      () => (failed = true),
    );
    poller = current;
    const tick = setInterval(() => (age = current.secondsSinceSuccess()), 1000);
    return () => {
      stopped = true;
      current.stop();
      poller = undefined;
      clearInterval(tick);
      clearInterval(updateTimer);
    };
  });
</script>

<svelte:window {onkeydown} onkeydowncapture={(e) => route.screen === "map" && spaghetti.key(e)} onresize={() => (narrowScreen = narrow())} />

{#snippet extra()}
  {#if spaghetti.active}
    <SpaghettiChip eaten={spaghetti.eaten} total={spaghetti.total} onoff={spaghetti.reset} />
  {/if}
{/snippet}

<div class="shell">
  <div class="rail" class:open={railOpen} bind:this={railEl} inert={narrowScreen && drawer !== null}>
    <Rail screen={route.screen} spinning={spaghetti.active} onlogo={route.screen === "map" ? spaghetti.logo : undefined} updateAvailable={updates?.available} onpick={(screen) => screen === route.screen && (railOpen = false)} />
  </div>
  {#if railOpen}
    <button type="button" class="scrim" aria-label={t("common.close")} tabindex="-1" onclick={() => (railOpen = false)}></button>
  {/if}
  <div class="column" inert={narrowScreen && drawer !== null}>
    <div class="top">
      <TopBar
        title={t(`rail.${route.screen}`)}
        online={!failed}
        {extra}
        {age}
        pending={model?.pending ?? 0}
        titles={model ? destinationTitles(model) : {}}
        decisions={model ? handEdits(model) : []}
        onopen={(key) => open(key, "overview")}
        onApply={() => go({ kind: "queue" })}
        ondiscard={refresh}
        onmenu={(button) => {
          railReturn = button;
          railOpen = true;
        }}
      />
      {#if storageMissing}
        <p class="banner" role="status">{t("api.storageMissing")}</p>
      {/if}
    </div>
    {#if route.screen === "settings"}
      <!-- Settings and the profile (with its logout) do not wait for the router. -->
      <main>
        <SettingsScreen section={route.section} clients={model?.clients ?? []} {user} {updates} onupdates={acceptUpdates} onrestore={afterRestore} onimport={refresh} pendingCount={model?.pending ?? 0} />
      </main>
    {:else if model}
      <main>
        {#if route.screen === "journal"}
          <JournalScreen {model} />
        {:else}
          <MapView
            {model}
            {selected}
            noodles={spaghetti.active ? spaghetti.progress : undefined}
            editing={drawer?.kind === "object" && guard.dirty ? drawer.key : null}
            onselect={(s) => (s ? open(s.kind === "card" ? s.key : destinationKey(s.link.destination), "overview", s.kind === "link" ? s.link : undefined) : go(null))}
            onopen={(key) => open(key, "settings")}
            onadd={(kind) => go(kind === "vpn" ? { kind } : { kind: "new", what: kind })}
            onchanged={refresh}
          />
        {/if}
      </main>
      {#if route.screen === "map"}
        <StatusLine {model} />
      {/if}
    {:else}
      <main>
        {#if failed}
          <p>{t("app.retrying")}</p>
        {:else}
          <Skeleton rows={4} height={72} label={t("app.loading")} />
        {/if}
      </main>
    {/if}
  </div>
  <!-- The screen narrows by the drawer's width; the map measures its links again once that is over. -->
  <div
    class="slot"
    class:open={drawer !== null && model !== null}
    inert={drawer === null && kept !== null}
    ontransitionend={(e) => {
      if (e.target !== e.currentTarget || e.propertyName !== "width") return;
      if (!drawer) kept = null;
      window.dispatchEvent(new Event("resize"));
    }}
  >
    {#if model && kept}
      <DrawerHost
        {model}
        shown={kept}
        {held}
        closing={drawer === null}
        onclose={() => go(null)}
        onfinish={closeOf(kept)}
        ontab={(tab) => (drawer?.kind === "object" ? go({ ...drawer, tab }) : undefined)}
        onopen={(key) => open(key, "overview")}
        onchanged={refresh}
      />
    {/if}
  </div>
</div>
<Toasts />
{#if asking}
  <ConfirmDiscard onyes={() => asking?.(true)} ono={() => asking?.(false)} />
{/if}

<style>
  .shell {
    display: flex;
    min-height: 100vh;
  }
  .rail {
    position: sticky;
    top: 0;
    align-self: flex-start;
    flex: none;
    height: 100vh;
  }
  .column {
    flex: 1;
    min-width: 0;
  }
  .scrim {
    display: none;
  }
  .slot {
    position: sticky;
    top: 0;
    align-self: flex-start;
    flex: none;
    width: 0;
    height: 100vh;
    overflow: hidden;
    transition: width 150ms ease;
  }
  .slot.open {
    width: 380px;
  }
  /* The same 900 px as NARROW_PX in lib/board/drag.ts. */
  @media (max-width: 900px) {
    .rail {
      position: fixed;
      z-index: 25;
      transform: translateX(-100%);
      visibility: hidden;
    }
    .rail.open {
      transform: none;
      visibility: visible;
    }
    .slot {
      position: fixed;
      top: 0;
      right: 0;
      z-index: 26;
      transition: none;
    }
    .slot.open {
      width: 100%;
    }
    .scrim {
      display: block;
      position: fixed;
      inset: 0;
      z-index: 24;
      border: 0;
      background: var(--scrim);
    }
  }
  main {
    padding: 12px 16px;
  }
  .banner {
    margin: 0;
    padding: 8px 16px;
    color: var(--warning);
    border-bottom: 1px solid var(--line);
    font-size: var(--text-size-md);
  }
</style>
