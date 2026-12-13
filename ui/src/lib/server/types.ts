// Shapes of the JSON served by /api/v2, copied from the Rust serializers.

export type Timestamp = number;

/** An entity as stored: the applied value plus a pending draft over it. */
export type Draft<T> = { Upsert: T } | "Delete";
export interface Stored<T> {
  applied: T | null;
  draft: Draft<T> | null;
}

export type Members =
  | "All"
  | { Some: { networks: string[]; devices: string[] } };

export interface Group {
  id: number;
  name: string;
  members: Members;
}

export type DestinationKind =
  | "Domains"
  | "RouterDomains"
  | "Addresses"
  | "List"
  | "Everything";

export type PortSpec = { One: number } | { Range: [number, number] };

export interface Destination {
  id: number;
  name: string;
  kind: DestinationKind;
  domains: string[];
  list_url: string | null;
  ports: PortSpec[];
  resolvers: string[];
  internal: boolean;
  /** A router rule shown but not edited by UniFork. */
  read_only: string | null;
  /** Who: the groups whose members are the rule's sources. */
  groups: number[];
  /** Through what, in order: the first connected one carries the traffic. */
  exits: string[];
  enabled: boolean;
  /** Always on with two exits or more. */
  kill_switch: boolean;
}

export type AddressValue =
  | { Net: { addr: string; prefix: number } }
  | { Range: [string, string] };

export type Origin =
  | "Manual"
  | "Imported"
  | { Domain: string }
  | { List: { domain: string | null } };

export interface AddressEntry {
  value: AddressValue;
  origin: Origin;
  comment: string;
  first_seen: Timestamp;
  last_confirmed: Timestamp;
  watch_domain: string | null;
}

export interface DomainMoved {
  value: AddressValue;
  domain: string;
  now: string[];
}

export interface Freshness {
  last_success: Timestamp | null;
  stale: boolean;
  last_error: string | null;
  held: boolean;
  domain_moved: DomainMoved[];
}

/** Tracked addresses edited on the router by hand, waiting for a choice. */
export interface HandEdit {
  /** How many addresses the rule holds on the router. */
  router_count: number;
  /** How many addresses tracking gives now: what bringing it back writes. */
  tracked_count: number;
  /** When the tracked addresses were resolved, Unix seconds. */
  tracked_at: number;
  /** Some of the addresses only the router has, and how many there are. */
  added: string[];
  added_count: number;
  /** Some of the tracked addresses the router lacks, and how many there are. */
  removed: string[];
  removed_count: number;
  /**
   * Opaque token for the exact look the notice was shown for: the rule's revision
   * on the router and the tracked version. Send it back unchanged with a choice.
   */
  revision: string;
}

export interface DestinationEntry extends Stored<Destination> {
  addresses: AddressEntry[];
  applied_addresses: AddressEntry[];
  freshness: Freshness | null;
  /** Its tracked addresses were edited on the router and wait for a choice. */
  hand_edit?: HandEdit | null;
  /** The router rule the destination writes, once there is one. */
  rule_id: string | null;
  /** The exit the rule was last written with. */
  active_exit: string | null;
}

export type ExitKind = "Wan" | "WireGuard" | "OpenVpn" | { Other: string };
export type ExitStatus = "Connected" | "Connecting" | "Disconnected" | "Unknown";

/** The public address an exit was last seen leaving from. */
export interface ExitIpInfo {
  ip: string;
  country: string | null;
  country_iso: string | null;
  city: string | null;
  asn_org: string | null;
  /** Seconds since the epoch. */
  checked_at: number;
}

/** Why a public IP check was refused (422 `code`). */
export type IpCheckCode = "no_device" | "not_vpn" | "via_wan" | "timeout" | "failed";

export interface DetectedDevice {
  mac: string;
  name: string | null;
  ip: string | null;
}

export interface RouterSettings {
  self_device: string | null;
  /** What auto-detection finds in the router's clients; null when nothing matched. */
  detected: DetectedDevice | null;
}

export interface Exit {
  id: string;
  name: string;
  kind: ExitKind;
  enabled: boolean;
  status: ExitStatus;
  addresses: string[];
  peer: string | null;
  /** Address of the VPN server the tunnel is up with. */
  server: string | null;
  /** The last successful public IP check. */
  ip_info: ExitIpInfo | null;
  /** The local label set in UniFork. */
  label: string | null;
}

export interface Network {
  id: string;
  name: string;
  subnet: string | null;
  vlan: number | null;
  dhcp_dns: string[];
  local: boolean;
}

export interface Client {
  mac: string;
  name: string | null;
  ip: string | null;
  network: string | null;
  wired: boolean;
  online: boolean;
}

export interface Capabilities {
  kill_switch: boolean;
  router_domains: boolean;
  rule_order: "Undocumented" | "Explicit";
  max_addresses: number;
}

export interface Model {
  groups: Stored<Group>[];
  destinations: DestinationEntry[];
  exits: Exit[];
  networks: Network[];
  clients: Client[];
  capabilities: Capabilities;
  /** Destinations that catch the same traffic for different exits, drafts applied. */
  overlaps: Overlap[];
  /** Entities with a draft. */
  pending: number;
  /** A volume is mounted, so edits are kept. */
  persistent: boolean;
}

/** Who an overlap concerns: every device, one network or one device. */
export type OverlapWho = "all" | { network: string } | { device: string };

/** Two destinations whose rules catch the same traffic and send it to different exits. */
export interface Overlap {
  a: number;
  b: number;
  who: OverlapWho[];
  /** Shared domains, a sample. */
  domains: string[];
  /** Shared addresses no domain names, a sample. */
  addresses: string[];
  /** Both catch all traffic. */
  everything: boolean;
  /** The rule that likely wins; `null` when the router decides. */
  winner: number | null;
  /** The exit the winner's rule sends the traffic to, as forecast. */
  winner_exit: string | null;
  /** Why the winner wins, or why there is none: `split`, or `null` when the rules are equally specific for someone. */
  why: OverlapWhy | null;
}

export type OverlapWhy =
  | "device_over_network"
  | "device_over_all"
  | "network_over_all"
  | "address_over_domain"
  | "address_over_everything"
  | "domain_over_everything"
  /** The same rule wins for each of them, by more than one of the reasons above. */
  | "mixed"
  /** Without a winner: each rule wins for some of them. */
  | "split";

export type PlanAction = "local" | "create" | "update" | "delete" | "link";

/** One of UniFork's own reasons: the UI words it by `code`; the server text is the fallback. */
export interface CodeView {
  code: string;
  params: Record<string, string>;
}

export interface PlanItemView {
  id: string;
  action: PlanAction;
  title: string;
  writes_router: boolean;
  /** The destinations the item belongs to. */
  destinations: number[];
  blocked: string | null;
  /** The reasons in `blocked`, one by one. */
  blocked_codes?: CodeView[];
  needs_confirmation: boolean;
  addresses: number | null;
  kill_switch: boolean | null;
  /** The router rule's name for a rule item; for a delete, as the router has it. */
  rule_name?: string | null;
  /** A create of a linked rule the router no longer has. */
  recreate?: boolean;
}

export interface ApplyItemView {
  id: string;
  result: "applied" | "skipped" | "conflict" | "failed";
  reason: string | null;
  /** The reasons in `reason` when they are UniFork's own; a router error comes as text only. */
  codes?: CodeView[];
}

export interface RefreshView {
  outcome: "unchanged" | "new_current" | "held" | "failed" | "not_dynamic";
  version: number | null;
  reason: string | null;
  /** The held reason as a code; a failure comes as text only. */
  codes?: CodeView[];
  sync: ApplyItemView[] | null;
}

export interface GroupBody {
  name: string;
  all?: boolean;
  networks?: string[];
  devices?: string[];
}

export interface DestinationBody {
  name: string;
  kind: DestinationKind;
  domains?: string[];
  list_url?: string | null;
  /** `443, 8000-8010`; blank means all ports. */
  ports?: string;
  resolvers?: string[];
  internal?: boolean;
  addresses?: { value: string; comment?: string; watch_domain?: string | null }[];
}

/** `PUT /destinations/{id}/routing`: the destination's links and switches, saved as a draft. */
export interface RoutingBody {
  groups: number[];
  exits: string[];
  enabled: boolean;
  kill_switch: boolean;
}

/** One stored version of a destination's resolved addresses. */
export interface VersionSummary {
  id: number;
  created_at: Timestamp;
  status: "Current" | "Previous" | { Held: string };
  /** How many addresses the version holds. */
  count: number;
  added: number;
  removed: number;
}

/** Connection details of the router; the server never sends a secret value. */
export interface RouterInfo {
  kind: string;
  /** `scheme://host[:port]`. */
  controller: string;
  site: string;
  auth: "token" | "login";
  ca_pinned: boolean;
  capabilities: {
    kill_switch: boolean;
    router_domains: boolean;
    rule_order: "Undocumented" | "Explicit";
    max_addresses: number;
  };
}

/** The answer to a connection check: counts, or why the router could not be read. */
export type RouterCheck =
  | { ok: true; networks: number; exits: number; rules: number }
  | { ok: false; error: string };

export interface RefreshSummary {
  last_success: Timestamp | null;
  next_due: Timestamp | null;
  errors: Record<string, string>;
}

/** Timing, thresholds and retention of dynamic destination refresh. */
export interface RefreshSettings {
  resolvers: string[];
  ttl_min: number;
  ttl_max: number;
  list_minutes: number;
  stale_after: number;
  shrink: number;
  grow: number;
  widest_v4: number;
  widest_v6: number;
  keep_days: number;
  keep_count: number;
}

export type DropReason =
  | "Unroutable"
  | "Loopback"
  | "Multicast"
  | "LinkLocal"
  | "Reserved"
  | "Private"
  | "RouterLan"
  | "RouterOwn"
  | "VpnPeer"
  | "Resolver"
  | "TooWide"
  | "Unparsable";

/** An address or list line kept out of a destination, and why. */
export interface Dropped {
  value: string;
  origin: Origin;
  reason: DropReason;
}

/** What a destination would yield now; nothing is stored. */
export interface Preview {
  entries: AddressEntry[];
  dropped: Dropped[];
  errors: string[];
  over_limit: boolean;
}

/** One stored version in full; `added`/`removed` are against the Current version of the same config. */
export interface VersionDetail {
  id: number;
  created_at: Timestamp;
  status: VersionSummary["status"];
  entries: AddressEntry[];
  dropped: Dropped[];
  added: AddressValue[];
  removed: AddressValue[];
}

/** A VPN to create on the router (`POST /api/v2/exits`); `user` and `password` are OpenVPN only. */
export interface VpnBody {
  kind: "wireguard" | "openvpn";
  name: string;
  config: string;
  user?: string;
  password?: string;
}

/** One journal entry of `GET /events`; `text` is the Russian fallback for a `kind` without a translation. */
export interface EventView {
  id: number;
  /** Seconds since the epoch. */
  at: number;
  level: "info" | "warn" | "error";
  kind: string;
  /** `destination:5`, `exit:wg0`, `router`, ... */
  object: string;
  params: Record<string, string>;
  text: string;
}

export interface About {
  version: string;
  commit: string;
  date: string;
  target: string;
  install_method: "docker" | "systemd" | "other";
  router_version: string | null;
  site: string;
  database_size_bytes: number | null;
  uptime_seconds: number;
}

export type UpdateUnavailable = "docker" | "not_writable" | "not_systemd";
export type UpdateFailure = "unavailable" | "version" | "download" | "size" | "checksum" | "attestation" | "extract" | "backup" | "replace";

export interface UpdateStatus {
  enabled: boolean;
  available: boolean;
  automatic: boolean;
  unavailable: UpdateUnavailable | null;
  installation:
    | { state: "idle" | "installing" | "restarting" }
    | { state: "failed"; error: UpdateFailure };
  checked_at: number | null;
  failed: boolean;
  latest: { version: string; url: string; notes: string } | null;
}


export type BackupReason = "manual" | "schedule" | "before-apply" | "before-restore" | "before-update";

export interface BackupInfo {
  id: string;
  created_at: number;
  size: number;
  kind: "manual" | "automatic";
  reason: BackupReason;
  app_version: string;
  schema_version: number;
}

export interface BackupList {
  available: boolean;
  directory: string | null;
  backups: BackupInfo[];
}

export interface BackupSettings {
  enabled: boolean;
  schedule: "off" | "daily" | "weekly";
  weekday: number;
  minute: number;
  before_apply: boolean;
  before_restore: boolean;
  before_update: boolean;
  keep: number;
}

export interface SettingsImportPreview {
  token: string;
  replaces_drafts: boolean;
  changes: {
    action: "added" | "changed" | "removed";
    kind: "group" | "destination" | "refresh" | "exit_label";
    name: string;
  }[];
  unresolved: {
    code: "group" | "network" | "device" | "exit" | "exit_label";
    name: string;
    reference: string;
  }[];
  warnings: {
    code: "occupied_id" | "empty_group" | "protected_group" | "duplicate_exit" | "unrouted";
    name: string;
  }[];
}
