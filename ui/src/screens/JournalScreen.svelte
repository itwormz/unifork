<script lang="ts">
  import { onMount } from "svelte";
  import * as realApi from "../lib/server/api";
  import { t, type Wording } from "../lib/i18n";
  import { current, destinationKey, exitKey, groupKey, objectTitle } from "../lib/model/model";
  import type { EventView, Model } from "../lib/server/types";
  import EventList from "../components/EventList.svelte";
  import Button from "../ui/Button.svelte";
  import Field from "../ui/Field.svelte";
  import Section from "../ui/Section.svelte";
  import Skeleton from "../ui/Skeleton.svelte";
  import Select from "../ui/Select.svelte";

  interface Props {
    model: Model;
    api?: Pick<typeof realApi, "events">;
  }
  let { model, api = realApi }: Props = $props();

  const LIMIT = 200;

  /** Every object a journal entry may name: the router and the model's cards. */
  const objects = $derived([
    "router",
    ...model.groups.flatMap((s) => (current(s) ? [groupKey(current(s)!.id)] : [])),
    ...model.destinations.flatMap((s) => (current(s) ? [destinationKey(current(s)!.id)] : [])),
    ...model.exits.map((e) => exitKey(e.id)),
  ]);
  const options = $derived([
    { value: "", label: t("events.all") },
    ...objects.map((key) => ({ value: key, label: objectTitle(model, key) })),
  ]);

  let object = $state("");
  let list = $state<EventView[] | null>(null);
  let loadError = $state<Wording | null>(null);
  let loading = $state(false);
  let request = 0;

  /** Loads the journal for the chosen object; an answer to an earlier request is dropped. */
  async function load() {
    const mine = ++request;
    loading = true;
    loadError = null;
    try {
      const got = await api.events(object || undefined, LIMIT);
      if (mine === request) list = [...got].sort((a, b) => b.at - a.at || b.id - a.id);
    } catch (e) {
      if (mine === request) loadError = () => realApi.errorText(e);
    } finally {
      if (mine === request) loading = false;
    }
  }
  onMount(load);
</script>

<div class="screen">
  <Section>
    <div class="bar">
      <Field label={t("events.filter")}>
        {#snippet children(id)}
          <Select {id} bind:value={object} {options} onchange={load} />
        {/snippet}
      </Field>
      <Button onclick={load} disabled={loading}>{t("events.refresh")}</Button>
    </div>
  </Section>
  <Section>
    {#if loadError}
      <p class="error" role="alert">{loadError()}</p>
    {:else if list}
      <EventList events={list} {model} showObject />
    {:else}
      <!-- Rows of the journal's own height (32 px), so the list does not push the page when it arrives. -->
      <Skeleton rows={6} height={32} gap={0} label={t("events.loading")} />
    {/if}
  </Section>
</div>

<style>
  .screen {
    display: flex;
    flex-direction: column;
    gap: 16px;
    width: min(960px, 100%);
  }
  .bar {
    display: flex;
    align-items: flex-end;
    gap: 12px;
  }
  .bar :global(.field) {
    flex: 1;
  }
  p {
    margin: 0;
  }
  .error {
    color: var(--danger);
  }
</style>
