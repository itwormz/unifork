<script lang="ts">
  import { t } from "../lib/i18n";
  import Confirm from "./Confirm.svelte";

  interface Props {
    onyes: () => void;
    ono: () => void;
  }
  let { onyes, ono }: Props = $props();
</script>

<Confirm title={t("guard.ask")} lines={[]} confirmLabel={t("guard.discard")} cancelLabel={t("guard.keep")} onconfirm={onyes} oncancel={ono} />
