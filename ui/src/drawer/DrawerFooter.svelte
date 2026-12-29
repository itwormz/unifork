<script lang="ts">
  // The footer of a settings tab: «Delete» (danger) at the left, «Cancel» (text) and «Save» (primary) last.
  import { t } from "../lib/i18n";
  import Button from "../ui/Button.svelte";
  import FooterSlot from "./FooterSlot.svelte";

  interface Props {
    /** A save is running: the button shows it and takes no second click. */
    saving: boolean;
    /** The form cannot be changed now (read-only, marked for deletion). */
    disabled?: boolean;
    /** A failure that is not at a field: shown left of the buttons, so nothing moves. */
    error?: string | null;
    /** Only for an object that can be deleted. */
    ondelete?: () => void;
    deleteDisabled?: boolean;
    onsave: () => void;
    oncancel: () => void;
  }
  let { saving, disabled = false, error = null, ondelete, deleteDisabled = false, onsave, oncancel }: Props = $props();
</script>

<FooterSlot>
  {#if ondelete}<Button variant="danger" disabled={deleteDisabled || saving} onclick={ondelete}>{t("drawer.delete")}</Button>{/if}
  <span class="note" role={error ? "alert" : undefined}>{error ?? ""}</span>
  <Button variant="text" disabled={saving} onclick={oncancel}>{t("common.cancel")}</Button>
  <Button variant="primary" busy={saving} {disabled} onclick={onsave}>{t("settings.save")}</Button>
</FooterSlot>

<style>
  .note {
    flex: 1;
    min-width: 0;
    color: var(--danger);
    font-size: var(--text-size-sm);
    overflow-wrap: anywhere;
  }
</style>
