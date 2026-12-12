import type { Key } from "../i18n";
import type { Model, VpnBody } from "../server/types";

/** What the server takes: WireGuard up to 32 KiB, OpenVPN up to 64 KiB. */
export const MAX_CONFIG_BYTES: Record<VpnBody["kind"], number> = { wireguard: 32 * 1024, openvpn: 64 * 1024 };

export const tooLargeKey = (kind: VpnBody["kind"]): Key => (kind === "wireguard" ? "vpn.err.tooLargeWg" : "vpn.err.tooLarge");

export interface VpnForm {
  kind: VpnBody["kind"];
  name: string;
  config: string;
  user: string;
  password: string;
}

export type VpnErrors = Partial<Record<"name" | "config" | "credentials", Key>>;

/** Loose client-side checks; the server and the router have the last word. */
export function checkVpn(form: VpnForm, model: Model): VpnErrors {
  const errors: VpnErrors = {};
  const name = form.name.trim();
  const length = [...name].length;
  if (length < 1 || length > 100) errors.name = "check.nameLength";
  else if (/\p{Cc}/u.test(name)) errors.name = "check.nameControl";
  else if (model.exits.some((e) => e.name.trim().toLowerCase() === name.toLowerCase())) errors.name = "vpn.err.duplicate";

  const config = form.config;
  if (!config.trim()) errors.config = "vpn.err.configEmpty";
  else if (new TextEncoder().encode(config).length > MAX_CONFIG_BYTES[form.kind]) errors.config = tooLargeKey(form.kind);
  else if (form.kind === "wireguard") {
    if (!/^\s*\[Interface\]/im.test(config) || !/^\s*\[Peer\]/im.test(config)) errors.config = "vpn.err.wireguard";
  } else if (!/^\s*remote\s+\S/m.test(config)) errors.config = "vpn.err.openvpn";

  if (form.kind === "openvpn" && (!form.user.trim() || !form.password.trim())) errors.credentials = "vpn.err.credentials";
  return errors;
}

/** What the server says about a bad VPN request (fixed English texts) mapped to texts. */
export const VPN_SERVER_TEXTS: Record<string, Key> = {
  "name must be 1 to 100 characters": "check.nameLength",
  "name must not contain control characters": "check.nameControl",
  "invalid VPN profile name": "check.nameLength",
  "configuration must be 1 byte to 64 KiB": "vpn.err.tooLarge",
  "OpenVPN provider username and password are required": "vpn.err.credentials",
};

/** The driver's `Unsupported` errors come with this prefix. */
const UNSUPPORTED_PREFIX = "unsupported by this router: ";

/** The text for a 400 detail from the server, `undefined` when unknown. */
export function serverText(detail: string): Key | undefined {
  return VPN_SERVER_TEXTS[detail.startsWith(UNSUPPORTED_PREFIX) ? detail.slice(UNSUPPORTED_PREFIX.length) : detail];
}
