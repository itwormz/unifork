import { expect, test } from "vitest";
import { model } from "../../../tests/fixtures/model";
import {
  type CardView,
  columns,
  connections,
  destinationTitles,
  DIRECT,
  exitColor,
  flag,
  INACTIVE,
  inertReason,
  PALETTE,
} from "./model";
import { lang } from "../i18n";
import { links } from "./links";
import type { Destination, Model, Members } from "../server/types";

const card = (cards: CardView[], key: string) => cards.find((c) => c.key === key)!;
const segment = (m: Model, from: string, to: string) => links(m).find((l) => l.from === from && l.to === to);
/** The applied value of destination `id`, to edit in place. */
const applied = (m: Model, id: number): Destination => m.destinations.find((d) => d.applied?.id === id)!.applied!;

test("arrows_come_from_destination_fields", () => {
  const m = model();
  m.exits.push(
    { id: "a", name: "A", kind: "WireGuard", enabled: true, status: "Connected", addresses: [], peer: null, server: null, ip_info: null, label: null },
    { id: "b", name: "B", kind: "WireGuard", enabled: true, status: "Connected", addresses: [], peer: null, server: null, ip_info: null, label: null },
  );
  Object.assign(applied(m, 1), { groups: [1, 2], exits: ["a", "b"] });
  const mine = links(m).filter((l) => l.conn.destination === 1);

  expect(mine.map((l) => [l.from, l.to])).toEqual([
    ["group:1", "destination:1"],
    ["group:2", "destination:1"],
    ["destination:1", "exit:a"],
    ["destination:1", "exit:b"],
  ]);
});

test("columns_show_actual_exit_and_label", () => {
  const m = model();
  // A draft moves destination 1 to another exit: the map shows where traffic goes now.
  m.destinations[0].draft = { Upsert: { ...m.destinations[0].applied!, exits: ["wan1"] } };
  const { who, where, via } = columns(m);

  expect(who.map((c) => [c.key, c.title, c.subtitle])).toEqual([
    ["group:1", "Телефоны", "1 \u0441\u0435\u0442\u044c · 1 \u0443\u0441\u0442\u0440\u043e\u0439\u0441\u0442\u0432\u043e"],
    ["group:2", "Все устройства", "Все устройства"],
  ]);
  expect(where.map((c) => [c.key, c.subtitle])).toEqual([
    ["destination:1", "IP · 2"],
    ["destination:2", "Домен UniFi"],
    ["destination:3", "Домены · 1"],
    ["destination:4", "Список · 0"],
    ["destination:5", "Весь трафик"],
  ]);
  // The UniFork label wins over the router's name.
  expect(via.map((c) => [c.key, c.title, c.subtitle])).toEqual([
    ["exit:wan1", "Internet", "WAN · напрямую"],
    ["exit:vpn1", "Рабочий", "WireGuard · подключён"],
    ["exit:vpn2", "Backup", "OpenVPN · выключен"],
  ]);
  expect(card(via, "exit:vpn2").tone).toBe("muted");

  expect(links(m).filter((l) => l.conn.destination === 1).map((l) => [l.from, l.to, l.color, l.draft])).toEqual([
    ["group:1", "destination:1", DIRECT, true],
    ["destination:1", "exit:wan1", DIRECT, true],
  ]);
});

const selection = (networks: string[], devices: number): Members => ({
  Some: { networks, devices: Array.from({ length: devices }, (_, i) => `02:00:00:00:00:0${i + 1}`) },
});

test.each<[string, Members, string, string]>([
  ["all", "All", "\u0412\u0441\u0435 \u0443\u0441\u0442\u0440\u043e\u0439\u0441\u0442\u0432\u0430", "All devices"],
  ["named network", selection(["lan"], 0), "\u0421\u0435\u0442\u044c Trusted", "Network Trusted"],
  ["missing network name", selection(["missing"], 0), "1 \u0441\u0435\u0442\u044c", "1 network"],
  ["networks only", selection(["lan", "iot"], 0), "2 \u0441\u0435\u0442\u0438", "2 networks"],
  ["networks and devices", selection(["lan", "iot"], 3), "2 \u0441\u0435\u0442\u0438 · 3 \u0443\u0441\u0442\u0440\u043e\u0439\u0441\u0442\u0432\u0430", "2 networks · 3 devices"],
  ["one device", selection([], 1), "1 \u0443\u0441\u0442\u0440\u043e\u0439\u0441\u0442\u0432\u043e", "1 device"],
  ["three devices", selection([], 3), "3 \u0443\u0441\u0442\u0440\u043e\u0439\u0441\u0442\u0432\u0430", "3 devices"],
  ["five devices", selection([], 5), "5 \u0443\u0441\u0442\u0440\u043e\u0439\u0441\u0442\u0432", "5 devices"],
  ["empty selection", selection([], 0), "\u041d\u0435\u0442 \u0443\u0447\u0430\u0441\u0442\u043d\u0438\u043a\u043e\u0432", "No members"],
])("group_subtitle_for_%s", (_label, members, ru, en) => {
  const m = model();
  m.networks.find((network) => network.id === "lan")!.name = "Trusted";
  m.groups[0].applied!.members = members;

  const previous = lang.current;
  try {
    lang.set("ru");
    expect(card(columns(m).who, "group:1").subtitle).toBe(ru);
    lang.set("en");
    expect(card(columns(m).who, "group:1").subtitle).toBe(en);
  } finally {
    lang.set(previous);
  }
});

test("drafts_and_read_only_are_marked", () => {
  const m = model();
  m.destinations[1].applied!.read_only = "rule-7";
  m.groups[0].draft = "Delete";
  const { who, where } = columns(m);

  expect(card(where, "destination:5")).toMatchObject({ draft: true, badges: ["черновик"] });
  expect(card(where, "destination:1")).toMatchObject({ draft: false, badges: [] });
  expect(card(where, "destination:2").badges).toEqual(["только чтение"]);
  expect(card(who, "group:1")).toMatchObject({ draft: true, tone: "muted", badges: ["черновик", "удаление"] });
});

test("inert_reason_follows_the_map_value", () => {
  const m = model();
  const one = m.destinations[0]; // applied: groups [1], exits ["vpn1"]
  expect(inertReason(one)).toBe(null);

  one.applied!.groups = [];
  expect(inertReason(one)).toBe("noGroups");
  one.applied!.exits = [];
  expect(inertReason(one)).toBe("noGroups"); // the missing group still explains it
  one.applied!.groups = [1];
  expect(inertReason(one)).toBe("noExits");

  // The draft is what the map shows: it can make a live destination inert or fix it.
  one.applied!.exits = ["vpn1"];
  one.draft = { Upsert: { ...one.applied!, groups: [] } };
  expect(inertReason(one)).toBe("noGroups");
  one.draft = { Upsert: { ...one.applied!, groups: [2] } };
  expect(inertReason(one)).toBe(null);
});

test("inert_reason_is_null_for_deletion_and_new_entries", () => {
  const m = model();
  const one = m.destinations[0];
  one.applied!.groups = [];
  one.draft = "Delete";
  expect(inertReason(one)).toBe(null);

  expect(inertReason(m.destinations[4])).toBe(null); // draft Upsert with both links
  m.destinations[4].draft = { Upsert: { ...(m.destinations[4].draft as { Upsert: Destination }).Upsert, exits: [] } };
  expect(inertReason(m.destinations[4])).toBe("noExits");
});

test("inert_destinations_carry_the_card_badge", () => {
  const m = model();
  m.destinations[0].applied!.groups = [];
  const { where } = columns(m);

  expect(card(where, "destination:1").badges).toEqual(["не применится"]);
  expect(card(where, "destination:2").badges).toEqual([]);
});

test("exit_colors_follow_exit_order_and_wan_is_direct", () => {
  const m = model();
  expect(exitColor(m, "vpn1")).toBe(PALETTE[0]);
  expect(exitColor(m, "vpn2")).toBe(PALETTE[1]);
  expect(exitColor(m, "wan1")).toBe(DIRECT);
  expect(exitColor(m, "nope")).toBe(INACTIVE);
  expect(PALETTE).toEqual(["#6096ff", "#ac89fa", "#32ad91", "#d49652", "#7594aa"]);
  expect(DIRECT).toBe("#8190a6");
  // The stripe of a card is the colour of its exit.
  expect(card(columns(m).via, "exit:vpn1").color).toBe("#6096ff");
  expect(card(columns(m).where, "destination:1").color).toBe("#6096ff");
  expect(card(columns(m).who, "group:1").color).toBeNull();
});

test("disabled_destination_is_dashed_grey", () => {
  const m = model();
  const by = (id: number) => links(m).filter((l) => l.conn.destination === id);

  // Destination 4 is switched off.
  expect(by(4).map((l) => [l.from, l.to, l.color])).toEqual([
    ["group:2", "destination:4", INACTIVE],
    ["destination:4", "exit:wan1", INACTIVE],
  ]);
  expect(INACTIVE).toBe("var(--inactive-line)");
  // Destination 1 runs.
  expect(by(1).every((l) => l.color === "#6096ff")).toBe(true);
  // A destination that is off is greyed.
  expect(card(columns(m).where, "destination:4").color).toBe(INACTIVE);
});

test("switched_off_exit_mutes_only_its_card", () => {
  const m = model();
  // Destination 3 is on, but its exit vpn2 is off: the arrows keep their colour.
  expect(links(m).filter((l) => l.conn.destination === 3).every((l) => l.color === "#ac89fa")).toBe(true);
  expect(card(columns(m).via, "exit:vpn2").tone).toBe("muted");
  expect(card(columns(m).where, "destination:3").tone).toBe("normal");
});

test("destination_without_a_known_exit_is_dashed_grey", () => {
  const m = model();
  applied(m, 1).exits = ["gone"];
  expect(links(m).filter((l) => l.conn.destination === 1).every((l) => l.color === INACTIVE)).toBe(true);
  // No groups: nothing runs either.
  const n = model();
  applied(n, 3).groups = [];
  expect(links(n).filter((l) => l.conn.destination === 3).map((l) => [l.from, l.to, l.color])).toEqual([
    ["destination:3", "exit:vpn2", INACTIVE],
  ]);
});

test("destination_with_several_exits_fans_out", () => {
  const m = model();
  Object.assign(applied(m, 1), { groups: [1, 2], exits: ["vpn1", "vpn2"], kill_switch: true });

  const { where } = columns(m);
  expect(where.filter((c) => c.key === "destination:1")).toHaveLength(1);

  const out = links(m).filter((l) => l.from === "destination:1");
  expect(out.map((l) => [l.to, l.color])).toEqual([
    ["exit:vpn1", "#6096ff"],
    ["exit:vpn2", "#ac89fa"],
  ]);
});

test("stripe_and_group_arrows_follow_the_carrying_exit", () => {
  const m = model();
  // The rule runs on vpn2 now, though vpn1 is listed first.
  m.exits.find((e) => e.id === "vpn2")!.status = "Connected";
  Object.assign(applied(m, 1), { exits: ["vpn1", "vpn2"], kill_switch: true });
  m.destinations[0].active_exit = "vpn2";
  expect(card(columns(m).where, "destination:1").color).toBe("#ac89fa");
  expect(segment(m, "group:1", "destination:1")?.color).toBe("#ac89fa");

  // Not on the router yet: the first connected exit carries it (vpn2 is down again).
  m.exits.find((e) => e.id === "vpn2")!.status = "Disconnected";
  m.destinations[0].active_exit = null;
  applied(m, 1).exits = ["vpn2", "vpn1"];
  expect(card(columns(m).where, "destination:1").color).toBe("#6096ff");
  // An active exit left out of the list no longer counts.
  m.destinations[0].active_exit = "wan1";
  expect(segment(m, "group:1", "destination:1")?.color).toBe("#6096ff");

  applied(m, 1).enabled = false;
  expect(segment(m, "group:1", "destination:1")).toMatchObject({ color: INACTIVE });
});

test("every_segment_is_drawn_once_and_each_destination_is_reachable", () => {
  const m = model();
  Object.assign(applied(m, 1), { groups: [1, 2], exits: ["vpn1", "vpn2"] });
  const all = links(m);

  const ids = all.map((l) => `${l.from}>${l.to}`);
  expect(new Set(ids).size).toBe(ids.length);
  expect(all.filter((l) => l.conn.destination === 1)).toHaveLength(4);
  for (const id of [2, 3, 4, 5]) expect(all.filter((l) => l.conn.destination === id)).toHaveLength(2);
});

test("arrows_are_titled_by_their_destination", () => {
  const m = model();
  const titles = destinationTitles(m);
  expect(titles[1]).toBe("Офис");
  expect(titles[3]).toBe("Видео (выход выкл.)");
  expect(titles[4]).toBe("Список (выкл.)");
  // The drafted name wins, as on the card.
  m.destinations[2].draft = { Upsert: { ...m.destinations[2].applied!, name: "Видео HD" } };
  expect(destinationTitles(m)[3]).toBe("Видео HD (выход выкл.)");
});

test("stale_destination_is_warn", () => {
  const m = model();
  m.destinations[2].freshness = {
    last_success: 1,
    stale: false,
    last_error: "нет ответа",
    held: false,
    domain_moved: [{ value: { Net: { addr: "203.0.113.5", prefix: 32 } }, domain: "video.example.com", now: ["203.0.113.6"] }],
  };
  const { where } = columns(m);

  // Destination 4 is stale, held and off: stale wins over muted.
  expect(card(where, "destination:4")).toMatchObject({
    tone: "warn",
    badges: ["устарело", "ошибка обновления", "ждёт подтверждения"],
  });
  expect(card(where, "destination:3")).toMatchObject({
    tone: "warn",
    badges: ["ошибка обновления", "адрес домена сменился"],
  });
  expect(card(where, "destination:1").tone).toBe("normal");
});

test("connections_list_each_destination_on_its_cards", () => {
  const routes = connections(model());
  expect(routes["group:1"]).toEqual([
    { id: 1, text: "Офис → Рабочий" },
    { id: 3, text: "Видео → Backup (выход выкл.)" },
    { id: 5, text: "Всё → Internet" },
  ]);
  expect(routes["destination:1"]).toEqual([{ id: 1, text: "Телефоны → Рабочий" }]);
  expect(routes["exit:wan1"]).toEqual([
    { id: 4, text: "Все устройства → Список (выкл.)" },
    { id: 5, text: "Телефоны → Всё" },
  ]);

  // Several groups or exits are listed on one line per destination.
  const m = model();
  Object.assign(applied(m, 1), { groups: [1, 2], exits: ["vpn1", "vpn2"] });
  const many = connections(m);
  expect(many["destination:1"]).toEqual([{ id: 1, text: "Телефоны, Все устройства → Рабочий, Backup" }]);
  expect(many["exit:vpn2"]).toContainEqual({ id: 1, text: "Телефоны, Все устройства → Офис" });
});

test("flag_from_iso", () => {
  expect(flag("NL")).toBe("\u{1F1F3}\u{1F1F1}");
  expect(flag("nl")).toBe("\u{1F1F3}\u{1F1F1}");
  expect(flag(null)).toBe("");
  expect(flag("X")).toBe("");
  expect(flag("NLD")).toBe("");
  expect(flag("1A")).toBe("");
});

test("exit_card_shows_flag_and_public_ip_when_known", () => {
  const m = model();
  expect(card(columns(m).via, "exit:vpn1").detail).toBeUndefined();
  m.exits[1].ip_info = { ip: "203.0.113.50", country: null, country_iso: "NL", city: null, asn_org: null, checked_at: 1_700_000_000 };
  const vpn = card(columns(m).via, "exit:vpn1");
  // Its own line under the kind and state.
  expect(vpn.detail).toBe("\u{1F1F3}\u{1F1F1} 203.0.113.50");
  expect(vpn.subtitle).not.toContain("203.0.113.50");
});
