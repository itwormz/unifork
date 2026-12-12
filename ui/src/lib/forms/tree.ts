import type { Client, Model, Network } from "../server/types";

/** One branch of the tree; `network` is `null` for devices without a known network. */
export type TreeNode = { network: Network | null; devices: Client[] };

const label = (c: Client) => (c.name ?? "").toLowerCase() || c.mac.toLowerCase();
const byName = (a: string, b: string) => a.localeCompare(b, undefined, { sensitivity: "base" });

/** Networks by name, each with its devices by name then MAC; orphans last. */
export function tree(m: Model): TreeNode[] {
  const known = new Set(m.networks.map((n) => n.id));
  const sorted = [...m.clients].sort((a, b) => byName(label(a), label(b)) || byName(a.mac, b.mac));
  const nodes: TreeNode[] = [...m.networks]
    .sort((a, b) => byName(a.name, b.name))
    .map((network) => ({ network, devices: sorted.filter((c) => c.network === network.id) }));
  const orphans = sorted.filter((c) => c.network === null || !known.has(c.network));
  if (orphans.length) nodes.push({ network: null, devices: orphans });
  return nodes;
}

const bare = (s: string) => s.toLowerCase().replace(/[^0-9a-z]/g, "");

/** Name, MAC (with or without separators) or IP contains the query, ignoring case. */
export function matches(c: Client, q: string): boolean {
  const needle = q.trim().toLowerCase();
  if (!needle) return true;
  if ((c.name ?? "").toLowerCase().includes(needle)) return true;
  if ((c.ip ?? "").toLowerCase().includes(needle)) return true;
  if (c.mac.toLowerCase().includes(needle)) return true;
  const flat = bare(needle);
  return flat.length > 0 && bare(c.mac).includes(flat) && /^[0-9a-f:.-]+$/.test(needle);
}

/** Key of a node in expand state: the network id, or "" for the orphan node. */
export const nodeKey = (n: TreeNode) => n.network?.id ?? "";

/** Nodes to open while searching: those with a matching device. Empty query opens none. */
export function shownOpen(nodes: TreeNode[], q: string): Set<string> {
  const open = new Set<string>();
  if (!q.trim()) return open;
  for (const n of nodes) if (n.devices.some((c) => matches(c, q))) open.add(nodeKey(n));
  return open;
}
