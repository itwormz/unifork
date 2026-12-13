import type { Model } from "../../src/lib/server/types";

/** Seconds since the epoch of the fixture's "now". */
export const NOW = 1_700_000_000;

const net = (addr: string, prefix: number) => ({ Net: { addr, prefix } });
const entry = (addr: string, prefix: number, origin: "Manual" | "Imported", comment = "") => ({
  value: net(addr, prefix),
  origin,
  comment,
  first_seen: NOW - 86400,
  last_confirmed: NOW - 3600,
  watch_domain: null,
});
const destination = (
  id: number,
  name: string,
  kind: "Domains" | "RouterDomains" | "Addresses" | "List" | "Everything",
  extra: Record<string, unknown> = {},
) => ({
  id,
  name,
  kind,
  domains: [] as string[],
  list_url: null,
  ports: [],
  resolvers: [] as string[],
  internal: false,
  read_only: null,
  groups: [] as number[],
  exits: [] as string[],
  enabled: true,
  kill_switch: false,
  ...extra,
});

const office = [entry("192.0.2.10", 32, "Manual", "офис"), entry("198.51.100.0", 24, "Imported")];

/** A synthetic model shaped like the real `/api/v2/model` answer. */
export function model(): Model {
  return {
    groups: [
      {
        applied: { id: 1, name: "Телефоны", members: { Some: { networks: ["lan"], devices: ["02:00:00:00:00:01"] } } },
        draft: null,
      },
      { applied: { id: 2, name: "Все устройства", members: "All" }, draft: null },
    ],
    destinations: [
      {
        applied: destination(1, "Офис", "Addresses", {
          ports: [{ One: 443 }, { Range: [8000, 8010] }],
          groups: [1],
          exits: ["vpn1"],
        }),
        draft: null,
        addresses: office,
        applied_addresses: office,
        freshness: null,
        rule_id: "r1",
        active_exit: "vpn1",
      },
      {
        applied: destination(2, "Сайты", "RouterDomains", {
          domains: ["example.com"],
          groups: [2],
          exits: ["vpn1"],
          kill_switch: true,
        }),
        draft: null,
        addresses: [],
        applied_addresses: [],
        freshness: null,
        rule_id: "r2",
        active_exit: "vpn1",
      },
      {
        applied: destination(3, "Видео", "Domains", { domains: ["video.example.com"], groups: [1], exits: ["vpn2"] }),
        draft: null,
        addresses: [entry("203.0.113.9", 32, "Manual", "вручную")],
        applied_addresses: [],
        freshness: { last_success: NOW - 60, stale: false, last_error: null, held: false, domain_moved: [] },
        rule_id: "r3",
        active_exit: "vpn2",
      },
      {
        // Switched off: its rule stays on the router, disabled.
        applied: destination(4, "Список", "List", {
          list_url: "https://lists.example.com/list.txt",
          groups: [2],
          exits: ["wan1"],
          enabled: false,
        }),
        draft: null,
        addresses: [],
        applied_addresses: [],
        freshness: { last_success: NOW - 90000, stale: true, last_error: "таймаут", held: true, domain_moved: [] },
        rule_id: "r4",
        active_exit: "wan1",
      },
      {
        applied: null,
        // Never applied: no rule yet.
        draft: { Upsert: destination(5, "Всё", "Everything", { groups: [1], exits: ["wan1"] }) },
        addresses: [],
        applied_addresses: [],
        freshness: null,
        rule_id: null,
        active_exit: null,
      },
    ],
    exits: [
      { id: "wan1", name: "Internet", kind: "Wan", enabled: true, status: "Unknown", addresses: ["192.0.2.1"], peer: null, server: null, ip_info: null, label: null },
      { id: "vpn1", name: "Tunnel", kind: "WireGuard", enabled: true, status: "Connected", addresses: [], peer: "vpn.example.com", server: null, ip_info: null, label: "Рабочий" },
      { id: "vpn2", name: "Backup", kind: "OpenVpn", enabled: false, status: "Disconnected", addresses: [], peer: null, server: null, ip_info: null, label: null },
    ],
    networks: [
      { id: "lan", name: "LAN", subnet: "192.0.2.0/24", vlan: null, dhcp_dns: [], local: true },
      { id: "iot", name: "IoT", subnet: "198.51.100.0/24", vlan: 20, dhcp_dns: [], local: true },
      { id: "guest", name: "Guest", subnet: "203.0.113.0/24", vlan: 30, dhcp_dns: [], local: true },
      { id: "dmz", name: "DMZ", subnet: null, vlan: 40, dhcp_dns: [], local: false },
    ],
    clients: [
      { mac: "02:00:00:00:00:01", name: "Pixel", ip: "192.0.2.21", network: "lan", wired: false, online: true },
      { mac: "02:00:00:00:00:02", name: "Laptop", ip: "192.0.2.22", network: "lan", wired: true, online: false },
      { mac: "02:00:00:00:00:03", name: "Camera", ip: "198.51.100.5", network: "iot", wired: true, online: true },
      { mac: "02:00:00:00:00:04", name: null, ip: "203.0.113.7", network: "guest", wired: false, online: true },
      { mac: "02:00:00:00:00:05", name: "Printer", ip: null, network: null, wired: true, online: true },
    ],
    capabilities: { kill_switch: true, router_domains: true, rule_order: "Undocumented", max_addresses: 2048 },
    overlaps: [],
    pending: 2,
    persistent: true,
  };
}
