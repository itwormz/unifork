<script lang="ts">
  // «DNS now»: what the domains resolve to this moment, against the addresses
  // the router rule holds. Nothing is stored.
  import * as realApi from "../lib/server/api";
  import { addressKey, addressText, formatPorts } from "../lib/forms/destination";
  import { t, type Wording } from "../lib/i18n";
  import type { Destination, DestinationEntry } from "../lib/server/types";
  import Button from "../ui/Button.svelte";
  import KeyValue from "../ui/KeyValue.svelte";

  interface Props {
    entry: DestinationEntry;
    dest: Destination;
    api: Pick<typeof realApi, "previewDestination">;
  }
  let { entry, dest, api }: Props = $props();

  let busy = $state(false);
  let result = $state<{ added: number; gone: number; found: number; fresh: boolean; errors: string[] } | null>(null);
  let failure = $state<Wording | null>(null);
  let request = 0;

  // A result belongs to the destination it was asked for.
  $effect(() => {
    void dest.id;
    request++;
    result = null;
    failure = null;
    busy = false;
  });

  const keys = (list: { value: Parameters<typeof addressText>[0] }[]) =>
    new Set(list.map((a) => addressKey(addressText(a.value)) ?? addressText(a.value)));

  async function check() {
    const mine = ++request;
    busy = true;
    result = null;
    failure = null;
    try {
      const now = await api.previewDestination({
        name: dest.name,
        kind: "Domains",
        domains: dest.domains,
        resolvers: dest.resolvers,
        internal: dest.internal,
        ports: formatPorts(dest.ports),
      });
      if (mine !== request) return;
      // A domain whose lookup failed says nothing about its addresses: left out on both sides.
      const failed = new Set(dest.domains.filter((d) => now.errors.some((m) => m.startsWith(`${d}:`))));
      const answered = entry.applied_addresses.filter(
        (a) => !(typeof a.origin === "object" && "Domain" in a.origin && failed.has(a.origin.Domain)) && !(a.watch_domain && failed.has(a.watch_domain)),
      );
      const fresh = keys(now.entries);
      const applied = keys(answered);
      result = {
        added: [...fresh].filter((k) => !applied.has(k)).length,
        gone: [...applied].filter((k) => !fresh.has(k)).length,
        found: fresh.size,
        fresh: !entry.rule_id && entry.applied_addresses.length === 0,
        errors: now.errors,
      };
    } catch (e) {
      if (mine === request) failure = () => realApi.errorText(e);
    } finally {
      if (mine === request) busy = false;
    }
  }
</script>

<KeyValue label={t("dnsnow.now")}>
  <Button {busy} onclick={check}>{t("dnsnow.check")}</Button>
</KeyValue>
{#if result}
  <p class="result" aria-live="polite">
    {#if result.fresh}
      {t("dnsnow.notApplied")} · {t("dns.found", { n: result.found })}
    {:else if result.added === 0 && result.gone === 0 && result.errors.length === 0}
      {t("dnsnow.same")}
    {:else}
      {t("dnsnow.diff", { n: result.added, m: result.gone })}
    {/if}
  </p>
  {#each result.errors as message, i (i)}<p class="error">{message}</p>{/each}
{/if}
{#if failure}<p class="error" role="alert">{failure()}</p>{/if}

<style>
  p {
    margin: 0;
    font-size: var(--text-size-base);
  }
  .result {
    color: var(--muted);
  }
  .error {
    color: var(--danger);
  }
</style>
