// Synthetic model for the documentation screenshots.
function demoModel(lang) {
  const name = (en, ru) => lang === "ru" ? ru : en;
  const NOW = Date.parse("2026-12-12T12:00:00Z") / 1000;
  const group = (id, name, networks, devices) => ({
    applied: { id, name, members: { Some: { networks, devices } } },
    draft: null,
  });
  const net = (addr, prefix) => ({ Net: { addr, prefix } });
  const entry = (addr, prefix, comment = "", watch = null) => ({ value: net(addr, prefix), origin: "Manual", comment, first_seen: NOW - 86400 * 3, last_confirmed: NOW - 600, watch_domain: watch });
  const many = (base, n, prefix) => Array.from({ length: n }, (_, i) => entry(base + "." + (i * 8), prefix));
  const fresh = (extra = {}) => ({ last_success: NOW - 180, stale: false, last_error: null, held: false, domain_moved: [], ...extra });
  const dest = (id, name, kind, extra) => ({ id, name, kind, domains: [], list_url: null, ports: [], resolvers: [], internal: false, read_only: null, groups: [], exits: [], enabled: true, kill_switch: false, ...extra });
  const applied = (d, addresses, freshness, exit) => ({ applied: d, draft: null, addresses, applied_addresses: addresses, freshness, rule_id: "r" + d.id, active_exit: exit });
  const yt = [entry("203.0.113.10", 32, "", "youtube.com"), entry("203.0.113.11", 32, "", "googlevideo.com"), entry("203.0.113.12", 32, "", "ytimg.com"), entry("203.0.113.13", 32, "", "youtu.be")];
  const gpt = [entry("198.51.100.30", 32, "", "chatgpt.com"), entry("198.51.100.31", 32, "", "openai.com"), entry("198.51.100.32", 32, "", "oaistatic.com")];
  const ip = (ip, country, iso, city, org) => ({ ip, country, country_iso: iso, city, asn_org: org, checked_at: NOW - 3600 });
  return {
    groups: [
      group(1, name("Phones", "Телефоны"), [], ["02:00:00:00:01:01", "02:00:00:00:01:02", "02:00:00:00:01:03"]),
      group(2, name("Laptops", "Ноутбуки"), ["trusted"], []),
      group(3, name("Work laptop", "Рабочий ноутбук"), [], ["02:00:00:00:02:01"]),
      group(4, name("TV", "Телевизор"), [], ["02:00:00:00:03:01"]),
      group(5, name("Guests", "Гости"), ["guest"], []),
      group(6, name("Smart home", "Умный дом"), ["iot"], []),
    ],
    destinations: [
      applied(dest(1, "YouTube", "Domains", { domains: ["youtube.com", "googlevideo.com", "ytimg.com", "youtu.be"], groups: [1, 2, 4], exits: ["nl"] }), yt, fresh(), "nl"),
      applied(dest(2, "Netflix", "List", { list_url: "https://lists.example.com/netflix.txt", groups: [4], exits: ["nl", "de"] }), many("203.0.113", 14, 29), fresh({ held: true }), "nl"),
      applied(dest(3, "ChatGPT", "Domains", { domains: ["chatgpt.com", "openai.com", "oaistatic.com"], groups: [1, 2], exits: ["de"], kill_switch: true }), gpt, fresh(), "de"),
      applied(dest(4, "Telegram", "List", { list_url: "https://core.telegram.org/resources/cidr.txt", groups: [1, 2], exits: ["nl"] }), many("198.51.100", 12, 29), fresh(), "nl"),
      applied(dest(5, name("Work", "Работа"), "Addresses", { internal: true, groups: [3], exits: ["office"], kill_switch: true }), [entry("192.0.2.192", 27, name("Office network", "офисная сеть")), entry("192.0.2.224", 27, name("Warehouse", "склад"))], null, "office"),
      applied(dest(6, name("All internet", "Весь интернет"), "Everything", { groups: [5], exits: ["us"], kill_switch: true }), [], null, "us"),
      { applied: null, draft: { Upsert: dest(7, name("Xiaomi Cloud", "Облако Xiaomi"), "Domains", { domains: ["io.mi.com", "xiaomi.net"], groups: [6], exits: ["nl"] }) }, addresses: [], applied_addresses: [], freshness: null, rule_id: null, active_exit: null },
    ],
    exits: [
      { id: "nl", name: "WireGuard NL", kind: "WireGuard", enabled: true, status: "Connected", addresses: [], peer: "nl.vpn.example.net", server: "203.0.113.200", ip_info: ip("203.0.113.24", "Netherlands", "NL", "Amsterdam", "Example Hosting B.V."), label: null },
      { id: "de", name: "OpenVPN DE", kind: "OpenVpn", enabled: true, status: "Connected", addresses: [], peer: "de.vpn.example.net", server: "198.51.100.200", ip_info: ip("198.51.100.77", "Germany", "DE", "Frankfurt", "Example Cloud GmbH"), label: null },
      { id: "office", name: name("Office", "Офис"), kind: "WireGuard", enabled: true, status: "Connected", addresses: [], peer: "vpn.corp.example", server: null, ip_info: null, label: null },
      { id: "us", name: "WireGuard US", kind: "WireGuard", enabled: true, status: "Connected", addresses: [], peer: "us.vpn.example.net", server: null, ip_info: ip("203.0.113.140", "United States", "US", "New York", "Example Networks Inc."), label: null },
      { id: "jp", name: "OpenVPN JP", kind: "OpenVpn", enabled: false, status: "Disconnected", addresses: [], peer: null, server: null, ip_info: null, label: null },
      { id: "wan", name: "Internet 1", kind: "Wan", enabled: true, status: "Connected", addresses: ["192.0.2.1"], peer: null, server: null, ip_info: null, label: null },
    ],
    networks: [
      { id: "trusted", name: "Trusted", subnet: "192.0.2.0/26", vlan: null, dhcp_dns: [], local: true },
      { id: "iot", name: "IoT", subnet: "192.0.2.64/26", vlan: 20, dhcp_dns: [], local: true },
      { id: "guest", name: "Guest", subnet: "192.0.2.128/26", vlan: 30, dhcp_dns: [], local: true },
    ],
    clients: [
      { mac: "02:00:00:00:01:01", name: "iPhone", ip: "192.0.2.21", network: "trusted", wired: false, online: true },
      { mac: "02:00:00:00:01:02", name: "Pixel 8", ip: "192.0.2.22", network: "trusted", wired: false, online: true },
      { mac: "02:00:00:00:01:03", name: "iPad", ip: "192.0.2.23", network: "trusted", wired: false, online: false },
      { mac: "02:00:00:00:02:01", name: "ThinkPad", ip: "192.0.2.30", network: "trusted", wired: true, online: true },
      { mac: "02:00:00:00:03:01", name: "Apple TV", ip: "192.0.2.40", network: "trusted", wired: true, online: true },
    ],
    capabilities: { kill_switch: true, router_domains: true, rule_order: "Undocumented", max_addresses: 2048 },
    pending: 1,
    persistent: true,
  };
}

export function demoResponses(lang) {
  const backup = (created_at, reason, kind) => ({
    id: `demo-${created_at}`, created_at, size: 286720, kind, reason,
    app_version: "0.0.1", schema_version: 3,
  });

  return {
    "/api/v2/session": { user: "admin" },
    "/api/v2/model": demoModel(lang),
    "/api/v2/events": { events: [] },
    "/api/v2/settings/refresh/status": {
      last_success: 1797066000, next_due: 1797066900, errors: {},
    },
    "/api/v2/settings/refresh": {
      resolvers: ["192.0.2.53", "198.51.100.53"], ttl_min: 300, ttl_max: 3600,
      list_minutes: 60, stale_after: 3, shrink: 0.5, grow: 3, widest_v4: 8,
      widest_v6: 32, keep_days: 30, keep_count: 20,
    },
    "/api/v2/settings/backups": {
      enabled: true, schedule: "daily", weekday: 0, minute: 180,
      before_apply: true, before_restore: true, before_update: true, keep: 7,
    },
    "/api/v2/backups": {
      available: true, directory: "/state/backups",
      backups: [
        backup(1797044400, "before-apply", "automatic"),
        backup(1796958000, "schedule", "automatic"),
        backup(1796900000, "manual", "manual"),
        backup(1796871600, "schedule", "automatic"),
      ],
    },
    "/api/v2/about/updates": {
      enabled: true, available: true, checked_at: 1797066000, failed: false,
      automatic: false, unavailable: "docker", installation: { state: "idle" },
      latest: {
        version: "0.0.2",
        url: "https://github.com/itwormz/unifork/releases/tag/v0.0.2",
        notes: "## Fixes\n- Faster map\n- Clearer IP check",
      },
    },
    "/api/v2/about": {
      version: "0.0.1", commit: "a1b2c3d", date: "2026-12-11",
      target: "x86_64-unknown-linux-musl", install_method: "docker",
      router_version: null, site: "default", database_size_bytes: 286720,
      uptime_seconds: 273600,
    },
  };
}
