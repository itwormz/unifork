<script lang="ts">
  import * as realApi from "../lib/server/api";
  import { inUseText } from "../lib/forms/destination";
  import { t } from "../lib/i18n";
  import { destinationTitles } from "../lib/model/model";
  import { usedBy } from "../lib/model/usage";
  import type { Group, Model, Stored } from "../lib/server/types";
  import Button from "../ui/Button.svelte";
  import KeyValue from "../ui/KeyValue.svelte";
  import Section from "../ui/Section.svelte";
  import UsedBy from "./UsedBy.svelte";

  interface Props {
    model: Model;
    entry: Stored<Group>;
    group: Group;
    /** The card key (`group:2`). */
    objectKey: string;
    api?: Pick<typeof realApi, "revertGroup">;
    /** The model changed on the server: read it again. */
    onchanged: () => Promise<boolean> | void;
    onopen: (key: string) => void;
  }
  let { model, entry, group, objectKey, api = realApi, onchanged, onopen }: Props = $props();

  /** «3: a, b, c» or «—». */
  const list = (names: string[]) => (names.length ? `${names.length}: ${names.join(", ")}` : "—");
  const members = $derived.by(() => {
    if (group.members === "All") return null;
    const { networks, devices } = group.members.Some;
    return {
      networks: networks.map((id) => model.networks.find((n) => n.id === id)?.name ?? id),
      devices: devices.map((mac) => model.clients.find((c) => c.mac === mac)?.name ?? mac),
    };
  });
  const stateText = $derived(
    entry.draft === "Delete" ? t("common.draftDelete") : entry.draft ? t("common.draftChanged") : t("drawer.applied"),
  );

  let busy = $state(false);
  let error = $state<string | null>(null);

  /** Drops this group's draft: the applied value comes back, a marked delete is un-marked. */
  async function revert() {
    if (busy) return;
    busy = true;
    error = null;
    try {
      await api.revertGroup(group.id);
      await onchanged();
    } catch (e) {
      // A never-applied group a destination still uses answers 409, like its delete does.
      error = inUseText(e, destinationTitles(model)) ?? realApi.errorText(e);
    } finally {
      busy = false;
    }
  }
</script>

<Section>
  {#if members}
    <KeyValue label={t("bottom.networks")} value={list(members.networks)} />
    <KeyValue label={t("bottom.devices")} value={list(members.devices)} />
  {:else}
    <KeyValue label={t("bottom.devices")} value={t("model.allDevices")} />
  {/if}
  <KeyValue label={t("drawer.state")} value={stateText} />
  {#if entry.draft !== null}
    <Button busy={busy} disabled={busy} onclick={revert}>
      {entry.draft === "Delete" ? t("drawer.keep") : t("drawer.revert")}
    </Button>
    <!-- The line is always there while the button is: its height is reserved, nothing jumps. -->
    <p class="error revert-error" role="alert">{error ?? ""}</p>
  {/if}
</Section>
<UsedBy {model} keys={usedBy(model, objectKey)} {onopen} />

<style>
  p {
    margin: 0;
    font-size: 13px;
  }
  .error {
    color: var(--danger);
  }
  .revert-error {
    min-height: 1.2em;
  }
</style>
