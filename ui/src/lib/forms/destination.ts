// Checks of what the operator types into the destination editor, mirroring
// what the server accepts (src/model/address.rs, src/core/source.rs), so a
// mistake is shown at its field before anything is sent.

import { ApiError, errorText } from "../server/api";
import { t, type Key } from "../i18n";
import { destinationName } from "../model/model";
import { SERVER_RU } from "../i18n/ru";
import type {
  AddressEntry,
  AddressValue,
  DestinationBody,
  DestinationKind,
  DropReason,
  PortSpec,
  VersionSummary,
} from "../server/types";

export type Checked<T> = { ok: true; value: T } | { ok: false; error: string };

/** One address as a number with its family; `null` if it is not an IP. */
function ipNumber(text: string): { v6: boolean; n: bigint } | null {
  const v4 = (s: string): bigint | null => {
    const parts = s.split(".");
    if (parts.length !== 4) return null;
    let n = 0n;
    for (const p of parts) {
      if (!/^(0|[1-9]\d{0,2})$/.test(p) || Number(p) > 255) return null;
      n = (n << 8n) | BigInt(p);
    }
    return n;
  };
  if (!text.includes(":")) {
    const n = v4(text);
    return n === null ? null : { v6: false, n };
  }
  let head = text;
  let tail = 0n;
  let tailGroups = 0;
  const dot = text.lastIndexOf(".");
  if (dot >= 0) {
    const colon = text.lastIndexOf(":");
    const n = v4(text.slice(colon + 1));
    if (n === null) return null;
    tail = n;
    tailGroups = 2;
    head = text.slice(0, colon + 1) + "0:0";
  }
  const halves = head.split("::");
  if (halves.length > 2) return null;
  const groups = (s: string) => (s === "" ? [] : s.split(":"));
  const left = groups(halves[0]);
  const right = halves.length === 2 ? groups(halves[1]) : [];
  const all = [...left, ...right];
  if (!all.every((g) => /^[0-9a-fA-F]{1,4}$/.test(g))) return null;
  const count = all.length;
  if (halves.length === 1 ? count !== 8 : count > 7) return null;
  const fill = 8 - count;
  const full = [...left, ...Array<string>(halves.length === 2 ? fill : 0).fill("0"), ...right];
  let n = 0n;
  for (const g of full) n = (n << 16n) | BigInt(parseInt(g, 16));
  if (tailGroups) n = (n & ~0xffffffffn) | tail;
  return { v6: true, n };
}

/** A host, a CIDR network or an `a-b` range, IPv4 or IPv6; the value comes back as the server shows it. */
export function parseAddress(raw: string): Checked<string> {
  const text = raw.trim();
  const range = text.split(/[-–]/);
  if (range.length > 1) {
    const start = range.length === 2 ? ipNumber(range[0].trim()) : null;
    const stop = range.length === 2 ? ipNumber(range[1].trim()) : null;
    if (!start || !stop || start.v6 !== stop.v6 || start.n > stop.n) {
      return { ok: false, error: t("check.badRange", { text }) };
    }
    return { ok: true, value: `${range[0].trim()}-${range[1].trim()}` };
  }
  const [addr, prefix, ...rest] = text.split("/");
  const ip = ipNumber(addr);
  if (!ip || rest.length) return { ok: false, error: t("check.badIp", { text }) };
  if (prefix === undefined) return { ok: true, value: addr };
  const max = ip.v6 ? 128 : 32;
  if (!/^\d{1,3}$/.test(prefix) || Number(prefix) > max) {
    return { ok: false, error: t("check.badPrefix", { text }) };
  }
  return { ok: true, value: Number(prefix) === max ? addr : `${addr}/${Number(prefix)}` };
}

/**
 * What the server makes of a typed address, so two spellings of one value
 * match: the family, the number with host bits cleared and the prefix, or the
 * range ends. `null` when the text is not an address.
 */
export function addressKey(raw: string): string | null {
  const text = raw.trim();
  const range = text.split(/[-–]/);
  if (range.length > 2) return null;
  if (range.length === 2) {
    const start = ipNumber(range[0].trim());
    const stop = ipNumber(range[1].trim());
    if (!start || !stop || start.v6 !== stop.v6 || start.n > stop.n) return null;
    return `${start.v6 ? 6 : 4}:${start.n}-${stop.n}`;
  }
  const [addr, prefix, ...rest] = text.split("/");
  const ip = ipNumber(addr);
  if (!ip || rest.length) return null;
  const max = ip.v6 ? 128 : 32;
  if (prefix !== undefined && (!/^\d{1,3}$/.test(prefix) || Number(prefix) > max)) return null;
  const length = prefix === undefined ? max : Number(prefix);
  const host = BigInt(max - length);
  return `${ip.v6 ? 6 : 4}:${(ip.n >> host) << host}/${length}`;
}

/** How an address is written back into the editor. */
export function addressText(value: AddressValue): string {
  if ("Range" in value) return `${value.Range[0]}-${value.Range[1]}`;
  const { addr, prefix } = value.Net;
  return prefix === (addr.includes(":") ? 128 : 32) ? addr : `${addr}/${prefix}`;
}

/** A domain name: 2+ labels of 1-63 characters, at most 253 in all, last label not a number. */
export function checkDomain(raw: string): Checked<string> {
  const domain = raw.trim().replace(/\.+$/, "").toLowerCase();
  const labels = domain.split(".");
  const label = (l: string) =>
    l.length >= 1 && l.length <= 63 && (/[^\x00-\x7f]/.test(l) ||
      (/^[a-z0-9]([a-z0-9-]*[a-z0-9])?$/.test(l) && (l.slice(2, 4) !== "--" || l.startsWith("xn--"))));
  const good =
    domain.length <= 253 && labels.length >= 2 && labels.every(label) && !/^\d+$/.test(labels[labels.length - 1]);
  return good ? { ok: true, value: domain } : { ok: false, error: t("check.badDomain", { text: raw.trim() }) };
}

/** 1 to 100 characters, no control characters. */
export function checkName(raw: string): Checked<string> {
  const name = raw.trim();
  if (name.length === 0 || [...name].length > 100) return { ok: false, error: t("check.nameLength") };
  if (/[\x00-\x1f\x7f-\x9f]/.test(name)) return { ok: false, error: t("check.nameControl") };
  return { ok: true, value: name };
}

/** Non-empty trimmed lines without repeats. */
export function lines(text: string): string[] {
  return [...new Set(text.split("\n").map((l) => l.trim()).filter(Boolean))];
}

export const MAX_RESOLVERS = 5;

/** Resolver lines as plain IP addresses (no ranges or networks), or the first mistake. */
export function checkResolvers(text: string): Checked<string[]> {
  const list = lines(text);
  if (list.length > MAX_RESOLVERS) return { ok: false, error: t("settings.err.resolversMany") };
  for (const line of list) {
    const checked = /[/\-–]/.test(line) ? null : parseAddress(line);
    if (!checked?.ok) return { ok: false, error: t("check.badIp", { text: line }) };
  }
  return { ok: true, value: list };
}

/**
 * A list link the server takes (src/fetch/net.rs `check_list_url`): HTTPS on
 * port 443 to a DNS name, without credentials, query or fragment.
 */
export function checkListUrl(raw: string): Checked<string> {
  const text = raw.trim();
  if (!text) return { ok: false, error: t("check.needListUrl") };
  let url: URL;
  try {
    url = new URL(text);
  } catch {
    return { ok: false, error: t("check.listUrlBad") };
  }
  if (url.protocol !== "https:" || (url.port !== "" && url.port !== "443") || url.username || url.password || /[?#]/.test(text)) {
    return { ok: false, error: t("check.listUrlHttps") };
  }
  const host = url.hostname;
  if (!host.includes(".") || host.startsWith("[") || /^[\d.]+$/.test(host)) {
    return { ok: false, error: t("check.listUrlHost") };
  }
  return { ok: true, value: text };
}

/** A dropped address's reason in words; an unknown reason as it came. */
export const dropReasonText = (reason: DropReason): string => t(`drop.${reason}` as Key) ?? reason;

/** `443, 8000-8010`; blank means all ports. */
export function parsePorts(text: string): { ok: true; specs: PortSpec[] } | { ok: false; error: string } {
  const bad = (w: string) => ({ ok: false as const, error: t("check.badPort", { text: w }) });
  const port = (s: string) => (/^\d{1,5}$/.test(s.trim()) && Number(s) >= 1 && Number(s) <= 65535 ? Number(s) : null);
  const specs: PortSpec[] = [];
  for (const word of text.split(",").map((w) => w.trim()).filter(Boolean)) {
    const parts = word.split("-");
    if (parts.length === 1) {
      const p = port(word);
      if (p === null) return bad(word);
      specs.push({ One: p });
    } else {
      const [a, b] = parts.length === 2 ? [port(parts[0]), port(parts[1])] : [null, null];
      if (a === null || b === null || a > b) return bad(word);
      specs.push({ Range: [a, b] });
    }
  }
  return { ok: true, specs };
}

export const formatPorts = (specs: PortSpec[]): string =>
  specs.map((s) => ("One" in s ? String(s.One) : `${s.Range[0]}-${s.Range[1]}`)).join(", ");

/** What the server says about bad input (ModelError texts), with the field it belongs to. */
const SERVER_TEXTS: Record<string, { field: Field; key: Key }> = {
  "invalid IP address": { field: "values", key: "server.invalidIp" },
  "invalid IP range": { field: "values", key: "server.invalidRange" },
  "invalid range start": { field: "values", key: "server.rangeStart" },
  "invalid range end": { field: "values", key: "server.rangeEnd" },
  "invalid prefix length": { field: "values", key: "server.prefix" },
  "invalid domain": { field: "values", key: "server.domain" },
  [SERVER_RU.tooManyDomains]: { field: "values", key: "server.tooManyDomains" },
  "watch_domain is for manual addresses only": { field: "values", key: "server.watchDomain" },
  "comment must be up to 200 characters, one line": { field: "values", key: "server.comment" },
  [SERVER_RU.tooManyResolvers]: { field: "resolvers", key: "settings.err.resolversMany" },
  "invalid port": { field: "ports", key: "server.port" },
  "invalid port range": { field: "ports", key: "server.portRange" },
  "name must be 1 to 100 characters": { field: "name", key: "check.nameLength" },
  "name must not contain control characters": { field: "name", key: "check.nameControl" },
};
/** List link refusals, matched by their start. */
const LIST_URL_TEXTS: [string, Key][] = [
  [SERVER_RU.listUrlBad, "server.listUrlBad"],
  [SERVER_RU.listUrlPublic, "server.listUrlPublic"],
  [SERVER_RU.listUrlHttps, "server.listUrlHttps"],
];

export type Field = "name" | "values" | "ports" | "listUrl" | "resolvers";

/** The field a refused save belongs to, with the text to show; `null` when it is not about one field. */
export function serverFieldError(error: unknown): { field: Field; text: string } | null {
  if (!(error instanceof ApiError) || (error.status !== 400 && error.status !== 422)) return null;
  const raw = error.detail;
  const known = SERVER_TEXTS[raw];
  if (known) return { field: known.field, text: t(known.key) };
  const list = LIST_URL_TEXTS.find(([start]) => raw.startsWith(start));
  return list ? { field: "listUrl", text: t(list[1]) } : null;
}

/** "Remove the group from the destinations' links first: …" for a 409 in use; `null` for any other failure. */
export function inUseText(error: unknown, titles: Record<number, string>): string | null {
  if (!(error instanceof ApiError) || error.reason !== "in_use") return null;
  return t("group.inUse", { list: (error.destinations ?? []).map((id) => destinationName(id, titles)).join("; ") });
}

/** "Remove the VPN from the destinations' links first and apply: …" for a 409 in use; `null` for any other failure. */
export function vpnInUseText(error: unknown, titles: Record<number, string>): string | null {
  if (!(error instanceof ApiError) || error.reason !== "in_use") return null;
  return t("vpn.inUse", { list: (error.destinations ?? []).map((id) => destinationName(id, titles)).join("; ") });
}

/** The key two spellings of a domain share: the browser's punycode form (an international name and its `xn--` spelling). */
export function domainKey(domain: string): string {
  try {
    return new URL(`http://${domain}`).hostname;
  } catch {
    return domain.toLowerCase();
  }
}

/** A version's standing in words. */
export function versionStatusText(status: VersionSummary["status"]): string {
  if (status === "Current") return t("ver.status.current");
  if (status === "Previous") return t("ver.status.previous");
  return t("ver.status.held", { reason: status.Held });
}

/** Why a version could not become current; a version of other source settings is told apart. */
export function acceptErrorText(error: unknown): string {
  if (error instanceof ApiError && error.status === 409 && error.detail === SERVER_RU.otherConfig) {
    return t("ver.otherConfig");
  }
  return errorText(error);
}

export interface DestinationForm {
  name: string;
  kind: DestinationKind;
  domainsText: string;
  addressesText: string;
  portsText: string;
  internal: boolean;
  listUrl: string;
  /** Own DNS, one IP per line; blank means the default DNS. */
  resolversText: string;
  /** Stored addresses the operator dropped, as text. */
  removed: string[];
}

/**
 * Stored entries the editor lists with a remove button: manual and imported ones.
 * For the Addresses kind the manual ones are typed in the textarea instead.
 * Resolved addresses are never part of it; refresh owns them.
 */
export function storedList(kind: DestinationKind, entries: AddressEntry[]): AddressEntry[] {
  if (kind === "Domains" || kind === "List") return entries;
  return kind === "Addresses" ? entries.filter((a) => a.origin !== "Manual") : [];
}

/** Kinds whose addresses come from a source: they have own DNS, «internal» and versions. */
export const isDynamic = (kind: DestinationKind): boolean => kind === "Domains" || kind === "List";

/**
 * The body to send, or what is wrong by field. Stored entries stay unless
 * removed; `keptResolvers` go out unchanged for kinds without the own DNS field.
 */
export function buildBody(
  form: DestinationForm,
  stored: AddressEntry[],
  keptResolvers: string[],
): { errors: Partial<Record<Field, string>>; body: DestinationBody | null } {
  const errors: Partial<Record<Field, string>> = {};
  const { kind } = form;
  const dynamic = isDynamic(kind);
  const name = checkName(form.name);
  if (!name.ok) errors.name = name.error;
  const ports = parsePorts(form.portsText);
  if (!ports.ok) errors.ports = ports.error;

  const domains: string[] = [];
  if (kind === "Domains" || kind === "RouterDomains") {
    const bad: string[] = [];
    for (const line of lines(form.domainsText)) {
      const checked = kind === "Domains" ? checkDomain(line) : { ok: true as const, value: line.toLowerCase() };
      if (!checked.ok) bad.push(checked.error);
      else if (!domains.includes(checked.value)) domains.push(checked.value);
    }
    if (bad.length) errors.values = bad.join("; ");
    else if (domains.length === 0) errors.values = t("check.needDomain");
  } else if (kind === "List") {
    // The list has no domain field, but the domains it holds are part of its
    // source config: sent back as they are, so a save does not start a new one.
    for (const line of lines(form.domainsText)) {
      const checked = checkDomain(line);
      if (checked.ok && !domains.includes(checked.value)) domains.push(checked.value);
    }
  }

  const addresses: NonNullable<DestinationBody["addresses"]> = [];
  const seen = new Set<string>();
  const add = (value: string, comment: string, watch: string | null) => {
    const key = addressKey(value) ?? value;
    if (seen.has(key)) return;
    seen.add(key);
    addresses.push(kind === "Addresses" ? { value, comment, watch_domain: watch } : { value, comment });
  };
  // Matched by value, not spelling: a retyped address keeps its comment.
  const byKey = new Map(stored.map((a) => [addressKey(addressText(a.value)), a]));
  if (kind === "Addresses") {
    const bad: string[] = [];
    for (const line of lines(form.addressesText)) {
      const checked = parseAddress(line);
      if (!checked.ok) bad.push(checked.error);
      else {
        const old = byKey.get(addressKey(checked.value));
        add(checked.value, old?.comment ?? "", old?.watch_domain ?? null);
      }
    }
    if (bad.length) errors.values = bad.join("; ");
  }
  for (const a of storedList(kind, stored)) {
    const text = addressText(a.value);
    if (!form.removed.includes(text)) add(text, a.comment, a.watch_domain);
  }
  if (kind === "Addresses" && !errors.values && addresses.length === 0) {
    errors.values = t("check.needAddress");
  }
  const url = checkListUrl(form.listUrl);
  if (kind === "List" && !url.ok) errors.listUrl = url.error;
  const resolvers = dynamic ? checkResolvers(form.resolversText) : { ok: true as const, value: keptResolvers };
  if (!resolvers.ok) errors.resolvers = resolvers.error;

  const body: DestinationBody | null =
    name.ok && ports.ok
      ? {
          name: name.value,
          kind,
          domains,
          list_url: kind === "List" && url.ok ? url.value : null,
          ports: form.portsText,
          resolvers: resolvers.ok ? resolvers.value : [],
          internal: dynamic && form.internal,
          addresses,
        }
      : null;
  return { errors, body };
}
