<script lang="ts">
  // The «Overview» tab: the main facts of the object, no inputs (only the check buttons).
  import * as realApi from "../lib/server/api";
  import type { Connection } from "../lib/model/links";
  import type { Model } from "../lib/server/types";
  import type { Subject } from "./subject";
  import DestinationOverview from "./DestinationOverview.svelte";
  import ExitOverview from "./ExitOverview.svelte";
  import GroupOverview from "./GroupOverview.svelte";

  interface Props {
    model: Model;
    subject: Subject;
    /** The card key of the subject. */
    objectKey: string;
    link?: Connection;
    api?: Pick<typeof realApi, "previewDestination" | "checkExitIp" | "saveRouting" | "revertGroup" | "revertDestination">;
    onchanged: () => Promise<boolean> | void;
    /** A «used in» row: open that object. */
    onopen: (key: string) => void;
  }
  let { model, subject, objectKey, link, api = realApi, onchanged, onopen }: Props = $props();
</script>

{#if subject.kind === "destination"}
  <DestinationOverview {model} entry={subject.entry} d={subject.d} {link} {api} {onchanged} {onopen} />
{:else if subject.kind === "group"}
  <GroupOverview {model} entry={subject.entry} group={subject.g} {objectKey} {onchanged} {onopen} />
{:else}
  <ExitOverview {model} exit={subject.exit} {api} {onchanged} {onopen} />
{/if}
