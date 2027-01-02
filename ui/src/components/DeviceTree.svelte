<script lang="ts">
  import { t } from "../lib/i18n";
  import { matches, nodeKey, shownOpen, tree } from "../lib/forms/tree";
  import type { Model } from "../lib/server/types";
  import Checkbox from "../ui/Checkbox.svelte";
  import Field from "../ui/Field.svelte";
  import Input from "../ui/Input.svelte";
  import LinkButton from "../ui/LinkButton.svelte";

  interface Props {
    model: Model;
    /** Ids of the networks selected whole. */
    networks: string[];
    /** MACs of the devices selected one by one. */
    devices: string[];
    disabled?: boolean;
    onnetwork: (id: string, on: boolean) => void;
    ondevice: (mac: string, on: boolean) => void;
  }
  let { model, networks, devices, disabled = false, onnetwork, ondevice }: Props = $props();

  let query = $state("");
  let expanded = $state<string[]>([]);

  const nodes = $derived(tree(model));
  const searching = $derived(query.trim() !== "");
  const forced = $derived(shownOpen(nodes, query));
  const visible = $derived(searching ? nodes.filter((n) => forced.has(nodeKey(n))) : nodes);
  /** Selected networks the router no longer lists. */
  const gone = $derived(networks.filter((id) => !model.networks.some((n) => n.id === id)));

  const isOpen = (key: string) => searching || expanded.includes(key);
  function toggle(key: string) {
    expanded = expanded.includes(key) ? expanded.filter((k) => k !== key) : [...expanded, key];
  }
</script>

<div class="tree">
  <Field label={t("group.search")}>
    {#snippet children(id)}
      <Input {id} type="search" bind:value={query} {disabled} oninput={(e) => e.stopPropagation()} onkeydown={(e) => e.key === "Enter" && e.preventDefault()} />
    {/snippet}
  </Field>

  {#each visible as node (nodeKey(node))}
    {const key = $derived(nodeKey(node))}
    {const whole = $derived(node.network !== null && networks.includes(node.network.id))}
    {const open = $derived(isOpen(key))}
    <div class="node">
      <div class="head">
        <LinkButton tone="inherit" wide expanded={open} disabled={searching} onclick={() => toggle(key)}>
          <span aria-hidden="true">{open ? "▾" : "▸"}</span>
          {node.network ? node.network.name : t("group.noNetwork")}
          <span class="muted">{node.network?.subnet ?? ""}</span>
        </LinkButton>
        {#if node.network}
          {const net = $derived(node.network)}
          <Checkbox
            hideLabel
            label={`${net.name}${net.subnet ? ` · ${net.subnet}` : ""}`}
            checked={whole}
            {disabled}
            onchange={(e) => onnetwork(net.id, (e.currentTarget as HTMLInputElement).checked)}
          />
        {/if}
      </div>
      {#if open}
        <ul>
          {#each node.devices.filter((c) => matches(c, query)) as c (c.mac)}
            <li>
              <Checkbox
                checked={whole || devices.includes(c.mac)}
                disabled={disabled || whole}
                onchange={(e) => ondevice(c.mac, (e.currentTarget as HTMLInputElement).checked)}
              >
                <span class="device">
                  <span class={["dot", { on: c.online }]} title={c.online ? t("group.online") : t("group.offline")}></span>
                  <span>{c.name || c.mac}</span>
                  <span class="muted">{c.ip ? `${c.ip} · ${c.mac}` : c.mac}</span>
                  {#if whole}<span class="muted">{t("group.inNetwork")}</span>{/if}
                </span>
              </Checkbox>
            </li>
          {/each}
        </ul>
      {/if}
    </div>
  {/each}

  {#each gone as id (id)}
    <Checkbox label={id} checked {disabled} onchange={(e) => onnetwork(id, (e.currentTarget as HTMLInputElement).checked)} />
  {/each}
  {#if searching && visible.length === 0}<p class="muted">{t("group.noMatches")}</p>{/if}
</div>

<style>
  .tree {
    display: flex;
    flex-direction: column;
    gap: 6px;
    font-size: var(--text-size-md);
  }
  .head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }
  ul {
    list-style: none;
    margin: 4px 0 4px 20px;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  /* Name and address start on the first line, beside the box, however they wrap. */
  .device {
    display: flex;
    align-items: baseline;
    gap: 8px;
  }
  .device .dot {
    flex: none;
    align-self: flex-start;
    margin-top: 6px;
    margin-top: calc((1lh - 8px) / 2);
  }
  .muted {
    color: var(--muted);
    font-size: var(--text-size-sm);
  }
  .dot {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--line);
  }
  .dot.on {
    background: var(--ok);
  }
  p {
    margin: 0;
  }
</style>
