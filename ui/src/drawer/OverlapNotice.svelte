<script lang="ts">
  // One overlap of the destination with another, at the top of its overview:
  // who and what both catch, and where that traffic likely goes.
  import { t } from "../lib/i18n";
  import { destinationTitle, goesLine, otherOf, whatLine, whoLine } from "../lib/model/overlaps";
  import type { Model, Overlap } from "../lib/server/types";
  import Icon from "../ui/Icon.svelte";

  interface Props {
    model: Model;
    overlap: Overlap;
    /** The destination whose overview this is. */
    id: number;
    onopen?: (key: string) => void;
  }
  let { model, overlap, id, onopen }: Props = $props();

  const other = $derived(otherOf(overlap, id));
  const otherName = $derived(destinationTitle(model, other));
  const known = $derived(overlap.winner !== null);
</script>

<section class="overlap" role="note">
  <h4><Icon name="warning" size={14} />{t("overlap.title", { name: otherName })}</h4>
  <dl>
    <dt>{t("overlap.who")}</dt>
    <dd>{whoLine(model, overlap, id)}</dd>
    <dt>{t("overlap.what")}</dt>
    <dd>{whatLine(overlap)}</dd>
    <dt>{t("overlap.goes")}</dt>
    <dd>{goesLine(model, overlap)}</dd>
  </dl>
  <p class="note">
    {known ? t("overlap.note") : t("overlap.noteUnknown")}
    {#if onopen}
      <button type="button" class="link" onclick={() => onopen(`destination:${other}`)}>
        {t("overlap.open", { name: otherName })}
      </button>
    {/if}
  </p>
</section>

<style>
  .overlap {
    padding: 12px;
    border-radius: var(--radius-surface);
    background: var(--warn-card);
    font-size: var(--text-size-base);
  }
  h4 {
    display: flex;
    align-items: center;
    gap: 6px;
    margin: 0 0 6px;
    font-size: var(--text-size-base);
    color: var(--warning);
  }
  dl {
    display: grid;
    grid-template-columns: max-content 1fr;
    gap: 4px 12px;
    margin: 0;
  }
  dt {
    color: var(--muted);
  }
  dd {
    margin: 0;
    overflow-wrap: anywhere;
  }
  .note {
    margin: 8px 0 0;
    font-size: var(--text-size-sm);
    color: var(--muted);
  }
  .link {
    padding: 0;
    border: 0;
    background: none;
    color: var(--focus);
    font: inherit;
    cursor: pointer;
  }
  .link:hover {
    text-decoration: underline;
  }
</style>
