<script lang="ts">
  import * as realApi from "../lib/server/api";
  import { reportHeld } from "../lib/shell/held.svelte";
  import { t } from "../lib/i18n";
  import { exitStatus, kindName } from "../lib/model/model";
  import { usedBy } from "../lib/model/usage";
  import type { Exit, Model } from "../lib/server/types";
  import IpCheck from "../components/IpCheck.svelte";
  import KeyValue from "../ui/KeyValue.svelte";
  import Section from "../ui/Section.svelte";
  import UsedBy from "./UsedBy.svelte";

  interface Props {
    model: Model;
    exit: Exit;
    api?: Pick<typeof realApi, "checkExitIp">;
    /** The IP check succeeded: re-read the model. */
    onchanged: () => Promise<boolean> | void;
    onopen: (key: string) => void;
  }
  let { model, exit, api = realApi, onchanged, onopen }: Props = $props();

  const server = $derived(exit.server ?? exit.peer ?? null);
  const vpn = $derived(exit.kind === "WireGuard" || exit.kind === "OpenVpn");

  // The IP check runs or asks: the drawer is held, so no other object replaces this one.
  let busy = $state(false);
  reportHeld(() => busy);
</script>

<Section>
  <KeyValue label={t("common.type")} value={kindName(exit.kind)} />
  <KeyValue label={t("exit.status")} value={exitStatus(exit.status)} />
  {#if exit.label}<KeyValue label={t("exit.routerName")} value={exit.name} />{/if}
  {#if vpn}<KeyValue label={t("exit.server")} value={server ?? "—"} />{/if}
</Section>
{#if vpn}
  <Section>
    <IpCheck {exit} {api} {onchanged} onbusy={(running) => (busy = running)} />
  </Section>
{/if}
<UsedBy {model} keys={usedBy(model, `exit:${exit.id}`)} {onopen} />
