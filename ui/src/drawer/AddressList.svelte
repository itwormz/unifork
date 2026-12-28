<script lang="ts">
  // The addresses the router rule holds now, grouped by where each came from:
  // by domain (in the destination's own order), then the list, then manual ones.
  // Nothing is fetched: the rows come straight from the model.
  import { addressText } from "../lib/forms/destination";
  import { lang, t } from "../lib/i18n";
  import type { AddressEntry, Destination } from "../lib/server/types";
  import Section from "../ui/Section.svelte";

  interface Props {
    entry: { applied_addresses: AddressEntry[] };
    dest: Destination;
  }
  let { entry, dest }: Props = $props();

  /** How many rows a collapsed group shows before the "more" button. */
  const SHOWN = 10;

  interface Group {
    key: string;
    label: string;
    rows: AddressEntry[];
  }

  const groups = $derived.by((): Group[] => {
    const byDomain = new Map<string, AddressEntry[]>();
    const list: AddressEntry[] = [];
    const manual: AddressEntry[] = [];
    for (const a of entry.applied_addresses) {
      if (typeof a.origin === "object" && "Domain" in a.origin) {
        const rows = byDomain.get(a.origin.Domain) ?? [];
        rows.push(a);
        byDomain.set(a.origin.Domain, rows);
      } else if (typeof a.origin === "object" && "List" in a.origin) {
        list.push(a);
      } else {
        manual.push(a);
      }
    }
    const out: Group[] = [];
    const seen = new Set<string>();
    // The destination's own domains first, in its order; a domain with no
    // address still gets a row so the operator sees it resolved to nothing.
    for (const d of dest.domains) {
      if (seen.has(d)) continue;
      seen.add(d);
      out.push({ key: `domain:${d}`, label: d, rows: byDomain.get(d) ?? [] });
    }
    // A domain the rule holds but the destination no longer lists comes after.
    for (const [d, rows] of byDomain) {
      if (!seen.has(d)) out.push({ key: `domain:${d}`, label: d, rows });
    }
    if (list.length) out.push({ key: "list", label: t("addr.fromList"), rows: list });
    if (manual.length) out.push({ key: "manual", label: t("addr.byHand"), rows: manual });
    return out;
  });

  let open = $state<Record<string, boolean>>({});
  const shown = (g: Group) => (open[g.key] ? g.rows : g.rows.slice(0, SHOWN));
  const hidden = (g: Group) => Math.max(0, g.rows.length - SHOWN);
  const confirmed = (a: AddressEntry) =>
    t("addr.confirmed", { when: new Date(a.last_confirmed * 1000).toLocaleString(lang.current) });
</script>

<Section title={t("addr.title")}>
  {#if entry.applied_addresses.length === 0}
    <p class="muted">{t("addr.empty")}</p>
  {:else}
    {#each groups as g (g.key)}
      <div class="group">
        <h4>{g.label}</h4>
        {#if g.rows.length === 0}
          <p class="muted">{t("addr.none")}</p>
        {:else}
          {#each shown(g) as a (addressText(a.value))}
            <p class="addr" title={confirmed(a)}>{addressText(a.value)}</p>
          {/each}
          {#if hidden(g) > 0 && !open[g.key]}
            <button type="button" class="link" onclick={() => (open[g.key] = true)}>
              {t("list.more", { n: hidden(g) })}
            </button>
          {:else if open[g.key] && g.rows.length > SHOWN}
            <button type="button" class="link" onclick={() => (open[g.key] = false)}>
              {t("list.collapse")}
            </button>
          {/if}
        {/if}
      </div>
    {/each}
  {/if}
</Section>

<style>
  p {
    margin: 0;
    font-size: var(--text-size-base);
  }
  .group {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  h4 {
    margin: 0;
    font-size: var(--text-size-sm);
    font-weight: 600;
    color: var(--muted);
  }
  .addr {
    font-family: var(--mono, ui-monospace, monospace);
    overflow-wrap: anywhere;
  }
  .muted {
    color: var(--muted);
    font-size: var(--text-size-sm);
  }
  .link {
    align-self: flex-start;
    padding: 0;
    border: 0;
    background: none;
    color: var(--focus);
    font-size: var(--text-size-sm);
    cursor: pointer;
  }
  .link:hover {
    text-decoration: underline;
  }
</style>
