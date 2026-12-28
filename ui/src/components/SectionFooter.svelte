<script lang="ts">
  import { t } from "../lib/i18n";
  import Button from "../ui/Button.svelte";

  interface Props {
    saving: boolean;
    /** A failure that is not at a field: shown left of the buttons, so nothing moves. */
    error?: string | null;
    onsave: () => void;
    oncancel: () => void;
  }
  let { saving, error = null, onsave, oncancel }: Props = $props();
</script>

<!-- Cancel, then Save at the right (S2 footer). -->
<footer>
  {#if error}<span class="error" role="alert">{error}</span>{/if}
  <Button variant="text" disabled={saving} onclick={oncancel}>{t("common.cancel")}</Button>
  <Button variant="primary" busy={saving} onclick={onsave}>{t("settings.save")}</Button>
</footer>

<style>
  footer {
    display: flex;
    justify-content: flex-end;
    align-items: center;
    gap: 8px;
  }
  .error {
    flex: 1;
    min-width: 0;
    color: var(--danger);
    font-size: var(--text-size-sm);
    overflow-wrap: anywhere;
  }
</style>
