<script lang="ts">
  import { lang, t } from "../lib/i18n";
  import { eventText } from "../lib/model/events";
  import { objectTitle } from "../lib/model/model";
  import type { EventView, Model } from "../lib/server/types";

  interface Props {
    events: EventView[];
    model: Model;
    /** Name the object of each entry: for a list that mixes objects. */
    showObject?: boolean;
  }
  let { events, model, showObject = false }: Props = $props();

  const stamp = (seconds: number) => new Date(seconds * 1000).toLocaleString(lang.current);
</script>

{#if events.length === 0}
  <p class="none">{t("events.none")}</p>
{:else}
  <ul>
    {#each events as e (e.id)}
      {const text = $derived(eventText(e, model))}
      <li class={[e.level, showObject && "fixed"]}>
        <time>{stamp(e.at)}</time>
        {#if showObject}<span class="level">{t(`events.level.${e.level}`)}</span>{/if}
        {#if showObject}<span class="object">{objectTitle(model, e.object)}</span>{/if}
        <span class="text" title={showObject ? text : undefined}>{text}</span>
      </li>
    {/each}
  </ul>
{/if}

<style>
  ul {
    margin: 0;
    padding: 0;
    list-style: none;
    font-size: var(--text-size-base);
  }
  li {
    display: flex;
    flex-wrap: wrap;
    gap: 2px 8px;
    padding: 2px 0;
    border-left: 3px solid transparent;
    padding-left: 6px;
  }
  /* One line of one height per entry on the journal screen; a long text is cut. */
  li.fixed {
    flex-wrap: nowrap;
    align-items: center;
    height: 32px;
    padding: 0 0 0 6px;
  }
  li.fixed > * {
    flex: none;
  }
  li.fixed .object {
    max-width: 24ch;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  li.fixed .text {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .warn {
    border-left-color: var(--warning);
  }
  .error {
    border-left-color: var(--danger);
  }
  time {
    font-variant-numeric: tabular-nums;
  }
  time,
  .level,
  .object {
    color: var(--muted);
  }
  .none {
    margin: 0;
    font-size: var(--text-size-base);
    color: var(--muted);
  }
</style>
