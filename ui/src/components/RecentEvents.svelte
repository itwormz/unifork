<script lang="ts">
  // The last five events of one object: read when the object changes and again
  // after each change (`version` grows); an older answer is dropped.
  import { untrack } from "svelte";
  import * as realApi from "../lib/server/api";
  import { t } from "../lib/i18n";
  import type { EventView, Model } from "../lib/server/types";
  import Skeleton from "../ui/Skeleton.svelte";
  import EventList from "./EventList.svelte";

  interface Props {
    /** The journal object (`destination:1`). */
    of: string;
    api: Pick<typeof realApi, "events">;
    model: Model;
    /** Grows after every edit: a reason to read again. */
    version: number;
  }
  let { of, api, model, version }: Props = $props();

  let events = $state<EventView[]>([]);
  let failed = $state(false);
  /** The first answer for this object is in: until then placeholders hold the list's place. */
  let loaded = $state(false);
  let asked = 0;
  let shownFor: string | undefined;

  async function load(object: string) {
    const mine = ++asked;
    let list: EventView[] | null = null;
    try {
      list = await api.events(object, 5);
    } catch {
      /* shown as an error line below */
    }
    if (mine !== asked) return;
    failed = list === null;
    events = list ?? [];
    loaded = true;
  }

  $effect(() => {
    const object = of;
    void version;
    untrack(() => {
      // Another object: the old list and error are not about it.
      if (object !== shownFor) {
        shownFor = object;
        events = [];
        failed = false;
        loaded = false;
      }
      void load(object);
    });
  });
</script>

{#if failed}
  <p class="error" role="alert">{t("events.loadFailed")}</p>
{:else if !loaded}
  <Skeleton rows={5} height={22} gap={0} label={t("events.loading")} />
{:else}
  <EventList {events} {model} />
{/if}

<style>
  .error {
    margin: 0;
    font-size: var(--text-size-md);
    color: var(--danger);
  }
</style>
