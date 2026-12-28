<script lang="ts">
  // What the typed domains resolve to now, asked of the router's DNS when the
  // editor opens and after the typing stops. Nothing is stored. The answer may
  // spell an international name in punycode: rows match by `domainKey`.
  import * as realApi from "../lib/server/api";
  import { addressText, checkDomain, checkResolvers, domainKey, lines } from "../lib/forms/destination";
  import { t, type Wording } from "../lib/i18n";
  import type { Preview } from "../lib/server/types";
  import Section from "../ui/Section.svelte";
  import Skeleton from "../ui/Skeleton.svelte";

  interface Props {
    domainsText: string;
    resolversText: string;
    internal: boolean;
    api: Pick<typeof realApi, "previewDestination">;
  }
  let { domainsText, resolversText, internal, api }: Props = $props();

  const DELAY = 500;

  const domains = $derived.by(() => {
    const out: string[] = [];
    for (const line of lines(domainsText)) {
      const checked = checkDomain(line);
      if (checked.ok && !out.includes(checked.value)) out.push(checked.value);
    }
    return out;
  });

  let waiting = $state(false);
  let answer = $state<{ asked: string[]; preview: Preview } | null>(null);
  let failure = $state<Wording | null>(null);
  let request = 0;

  $effect(() => {
    const asked = domains;
    const resolvers = checkResolvers(resolversText);
    const inside = internal;
    const mine = ++request;
    answer = null;
    failure = null;
    waiting = false;
    if (asked.length === 0 || !resolvers.ok) return;
    waiting = true;
    const timer = setTimeout(async () => {
      try {
        const preview = await api.previewDestination({
          name: "preview",
          kind: "Domains",
          domains: asked,
          resolvers: resolvers.value,
          internal: inside,
        });
        if (mine === request) answer = { asked, preview };
      } catch (e) {
        if (mine === request) failure = () => realApi.errorText(e);
      } finally {
        if (mine === request) waiting = false;
      }
    }, DELAY);
    return () => {
      clearTimeout(timer);
      request++;
    };
  });

  const named = (message: string, domain: string) => message.startsWith(`${domain}:`) || message.startsWith(`${domainKey(domain)}:`);
  const rows = $derived(
    (answer?.asked ?? []).map((domain) => {
      const key = domainKey(domain);
      return {
        domain,
        addresses: answer!.preview.entries
          .filter((e) => typeof e.origin === "object" && "Domain" in e.origin && domainKey(e.origin.Domain) === key)
          .map((e) => addressText(e.value)),
        errors: answer!.preview.errors.filter((m) => named(m, domain)),
      };
    }),
  );
  /** Errors that name none of the domains shown: still told, not dropped. */
  const other = $derived(answer ? answer.preview.errors.filter((m) => !answer!.asked.some((d) => named(m, d))) : []);
</script>

<!-- Always there: the answer arriving later pushes nothing below it. -->
<Section title={t("dnsnow.heading")}>
{#if waiting}
  <!-- A row per domain, of the answer's row height (one line, 4 px apart). -->
  <Skeleton rows={domains.length} height={18} gap={4} label={t("dnsnow.checking")} />
{:else if failure}
  <p class="error" role="alert">{failure()}</p>
{:else if answer}
  <div>
    <ul>
      {#each rows as r (r.domain)}
        <li data-testid="domain-check-row">
          <strong>{r.domain}</strong>
          {#each r.addresses as a (a)}<span class="addr">{a}</span>{/each}
          {#each r.errors as m (m)}<span class="error">{m}</span>{/each}
          {#if !r.addresses.length && !r.errors.length}<span class="hint">{t("dnsnow.empty")}</span>{/if}
        </li>
      {/each}
    </ul>
    {#each other as m, i (i)}<p class="error" data-testid="domain-check-other">{m}</p>{/each}
  </div>
{:else}
  <p class="hint">{t("dnsnow.idle")}</p>
{/if}
</Section>

<style>
  p,
  ul {
    margin: 0;
    font-size: var(--text-size-base);
  }
  ul {
    padding: 0;
    list-style: none;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  li {
    display: flex;
    flex-wrap: wrap;
    gap: 2px 8px;
    overflow-wrap: anywhere;
  }
  .hint {
    color: var(--muted);
  }
  .error {
    color: var(--danger);
  }
  .addr {
    font-family: ui-monospace, monospace;
  }
</style>
