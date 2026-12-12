[Русская версия](compatibility.ru.md)

# UniFi compatibility

These checks used a UniFi gateway and its local HTTPS API. The controller and gateway firmware version numbers were not recorded. The results describe the tested setup.

| Feature | Verified behavior |
|---|---|
| Connection and inventory | HTTPS with certificate validation and a local API key returned policy-based routing (PBR) rules, WAN interfaces and VPN clients. |
| Policy-based routing | Created, read, updated and deleted rules for IP/CIDR, native domain and any destination. Readback confirmed source and VPN exit changes, renames and disabled state. UniFi rejected invalid domains and UniFork rejected stale edits. |
| Address and port filters | UniFi stored IP ranges, single ports and port ranges. It retained port filters on IP/CIDR and domain destinations but dropped them on IP ranges. UniFork rejects that combination. |
| Dynamic destinations | DNS and HTTPS sources supported previews, static addresses alongside fetched addresses and periodic refresh. Scheduling resumed after restart. A failed DNS lookup preserved the last applied list. IPv4 and IPv6 changes were applied without restart. |
| VPN | UniFi accepted WireGuard and OpenVPN imports. A WireGuard IPv4 interface address required a prefix length. OpenVPN enable and disable worked from the dashboard. UniFi reported both protocols connected and IPv4 HTTPS traffic used the expected VPN exits. Removing temporary rules restored the original exit. |
| Dashboard | Chromium checks covered sign-in, sign-out, authenticated API access, settings, source sets, rule and draft editing, VPN management and the OpenVPN form on a narrow screen. Source sets and incomplete drafts survived a reload. |

Temporary rules and profiles were removed after testing and the original configuration was checked.

## Containers

On amd64, the static binary passed checks for non-root execution (UID 65532), a read-only root filesystem, DNS and HTTPS with a custom CA on scratch, Chainguard Static and Google Distroless Static Nonroot. The HTTPS fixture checked API key handling and both UniFi response formats. The default runtime is scratch. Application compatibility on arm64 was not tested.
