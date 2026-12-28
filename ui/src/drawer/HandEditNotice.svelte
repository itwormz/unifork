<script lang="ts">
  // The router's list of a tracked destination was edited by hand: what differs,
  // and the two ways out side by side. Until a choice the router's list stands.
  import { lang, t } from "../lib/i18n";
  import { named, routerLine } from "../lib/model/handedits";
  import * as realApi from "../lib/server/api";
  import { reportHeld } from "../lib/shell/held.svelte";
  import type { Destination, HandEdit } from "../lib/server/types";
  import Button from "../ui/Button.svelte";
  import Icon from "../ui/Icon.svelte";

  interface Props {
    d: Destination;
    edit: HandEdit;
    /** Another notice is shown too: only the router's list and short choices. */
    compact?: boolean;
    api?: Pick<typeof realApi, "keepHandEdit" | "restoreHandEdit">;
    /** The model changed on the server: read it again. */
    onchanged: () => Promise<boolean> | void;
  }
  let { d, edit, compact = false, api = realApi, onchanged }: Props = $props();

  /** `domains` or `list`: how the destination is tracked. */
  const by = $derived(d.kind === "List" ? "list" : "domains");
  const time = $derived(
    new Date(edit.tracked_at * 1000).toLocaleTimeString(lang.current, { hour: "2-digit", minute: "2-digit" }),
  );

  let busy = $state(false);
  // The drawer stays while a choice runs: its outcome is told here.
  reportHeld(() => busy);
  /** A refused choice, told only beside the destination it was about. */
  let failure = $state<{ id: number; text: string } | null>(null);
  const error = $derived(failure?.id === d.id ? failure.text : null);
  /** A choice that went through while the model could not be read again: the edit shown is made. */
  let chosen = $state<{ id: number; revision: string } | null>(null);
  const made = $derived(chosen?.id === d.id && chosen.revision === edit.revision);

  async function choose(action: (id: number, revision: string) => Promise<void>) {
    if (busy || made) return;
    const id = d.id;
    const revision = edit.revision;
    busy = true;
    failure = null;
    try {
      await action(id, revision);
      if ((await onchanged()) === false) {
        chosen = { id, revision };
        failure = { id, text: t("handEdit.doneUnread") };
      }
    } catch (e) {
      // 409: the rule moved on the router, or the edit is gone: show the new look.
      const moved = e instanceof realApi.ApiError && e.status === 409;
      if (e instanceof realApi.ApiError && e.code === "not_saved") {
        // The router took the choice; the server saves it at its next look.
        chosen = { id, revision };
        failure = { id, text: t("handEdit.notSaved") };
      } else if (!moved) {
        failure = { id, text: realApi.errorText(e) };
      } else {
        const shown = (await onchanged()) !== false;
        failure = { id, text: t(shown ? "handEdit.moved" : "handEdit.movedUnread") };
      }
    } finally {
      busy = false;
    }
  }
</script>

<section class="hand-edit" role="note" aria-label={t("handEdit.title")}>
  <h4><Icon name="warning" size={14} />{t("handEdit.title")}</h4>
  <dl>
    {#if !compact}
      <dt>{t(`handEdit.by.${by}`)}</dt>
      <dd>{t("handEdit.tracked", { n: edit.tracked_count, time })}</dd>
    {/if}
    <dt>{t("handEdit.onRouter")}</dt>
    <dd>{routerLine(edit)}</dd>
    {#if !compact}
      <dt>{t("handEdit.now")}</dt>
      <dd>{t(`handEdit.nowValue.${by}`)}</dd>
    {/if}
  </dl>
  <div class="options">
    <div class="option">
      <h5>{t("handEdit.keepTitle")}</h5>
      <ul>
        <li>{t("handEdit.keepRouter", { n: edit.router_count })}</li>
        {#if !compact}<li>{t("handEdit.keepKind")}</li>{/if}
        <li>{t(`handEdit.keepStops.${by}`)}</li>
      </ul>
      <Button variant="secondary" disabled={busy || made} onclick={() => choose(api.keepHandEdit)}>
        {t("handEdit.keep", { n: edit.router_count })}
      </Button>
    </div>
    <div class="option">
      <h5>{t(`handEdit.restoreTitle.${by}`)}</h5>
      <ul>
        <li>{t("handEdit.restoreRouter", { n: edit.tracked_count })}</li>
        {#if edit.added_count > 0}<li>{t("handEdit.restoreDrops", { list: named(edit.added, edit.added_count) })}</li>{/if}
        {#if edit.removed_count > 0 && !compact}
          <li>{t("handEdit.restoreBrings", { list: named(edit.removed, edit.removed_count) })}</li>
        {/if}
        {#if !compact}<li>{t(`handEdit.restoreGoesOn.${by}`)}</li>{/if}
      </ul>
      <Button variant="secondary" disabled={busy || made} onclick={() => choose(api.restoreHandEdit)}>
        {t("handEdit.restore", { n: edit.tracked_count })}
      </Button>
    </div>
  </div>
  {#if error}<p class="error" role="alert">{error}</p>{/if}
</section>

<style>
  .hand-edit {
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
  .options {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(180px, 1fr));
    gap: 8px;
    margin-top: 12px;
  }
  .option {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 6px;
    padding: 12px;
    border: 1px solid var(--line);
    border-radius: var(--radius-surface);
    background: var(--card);
  }
  h5 {
    margin: 0;
    font-size: var(--text-size-base);
  }
  ul {
    flex: 1;
    margin: 0;
    padding-left: 16px;
    font-size: var(--text-size-sm);
    color: var(--muted);
    overflow-wrap: anywhere;
  }
  .error {
    margin: 8px 0 0;
    color: var(--danger);
  }
</style>
