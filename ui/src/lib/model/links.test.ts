import { expect, test } from "vitest";
import { model } from "../../../tests/fixtures/model";
import {
  carrier,
  connection,
  copy,
  linkKey,
  linkRefusal,
  links,
  litBy,
  reordered,
  relinked,
  withLink,
  withoutLink,
} from "./links";
import type { Destination, DestinationEntry, Exit, Model } from "../server/types";

const entry = (m: Model, id: number): DestinationEntry =>
  m.destinations.find((d) => (d.draft && d.draft !== "Delete" ? d.draft.Upsert : d.applied)?.id === id)!;
/** The applied value of destination `id`, to edit in place. */
const applied = (m: Model, id: number): Destination => entry(m, id).applied!;
const vpn = (id: string, status: Exit["status"]): Exit => ({
  id,
  name: id,
  kind: "WireGuard",
  enabled: true,
  status,
  addresses: [],
  peer: null,
  server: null,
  ip_info: null,
  label: null,
});
const body = { groups: [1, 2], exits: ["a", "b", "c"], enabled: true, kill_switch: false };

test("carrier_prefers_a_connected_active_exit_then_the_first_connected_then_the_first", () => {
  const m = model();
  m.exits.push(vpn("vpn3", "Connected"));
  const e = entry(m, 1);
  // vpn2 is down, vpn1 and vpn3 are up.
  applied(m, 1).exits = ["vpn2", "vpn3", "vpn1"];
  e.active_exit = "vpn1";
  expect(carrier(m, e)).toBe("vpn1");
  e.active_exit = "vpn2";
  expect(carrier(m, e)).toBe("vpn3");
  // An active exit that the list no longer has does not count.
  e.active_exit = "wan1";
  expect(carrier(m, e)).toBe("vpn3");
  e.active_exit = null;
  applied(m, 1).exits = ["wan1", "vpn2"];
  expect(carrier(m, e)).toBe("wan1");
  applied(m, 1).exits = [];
  expect(carrier(m, e)).toBeNull();
});

test("links_mark_standby_order_and_shield", () => {
  const m = model();
  applied(m, 1).exits = ["vpn1", "vpn2"];
  // Several exits alone earn no shield: Kill Switch is the user's choice.
  expect(links(m).some((l) => l.conn.destination === 1 && l.shield)).toBe(false);
  applied(m, 1).kill_switch = true;
  const out = links(m).filter((l) => l.conn.destination === 1 && l.conn.exit);
  expect(out.map((l) => [l.to, l.order, l.standby, l.shield])).toEqual([
    ["exit:vpn1", 1, false, true],
    ["exit:vpn2", 2, true, false],
  ]);
  // One shield per destination, on the link of the exit that carries, even when it is not first.
  applied(m, 1).exits = ["vpn2", "vpn1"];
  const failedOver = links(m).filter((l) => l.conn.destination === 1 && l.conn.exit);
  expect(failedOver.map((l) => [l.to, l.standby, l.shield])).toEqual([
    ["exit:vpn2", true, false],
    ["exit:vpn1", false, true],
  ]);
  // One exit: no number; the shield is the Kill Switch.
  const one = links(model()).filter((l) => l.to.startsWith("exit:"));
  expect(one.every((l) => l.order === null && !l.standby)).toBe(true);
  expect(one.find((l) => l.conn.destination === 1)!.shield).toBe(false);
  expect(one.find((l) => l.conn.destination === 2)!.shield).toBe(true);
});

test("links_follow_the_draft", () => {
  const m = model();
  entry(m, 1).draft = { Upsert: { ...applied(m, 1), groups: [2], exits: ["wan1"] } };
  const mine = links(m).filter((l) => l.conn.destination === 1);
  expect(mine.map((l) => [l.from, l.to, l.draft])).toEqual([
    ["group:2", "destination:1", true],
    ["destination:1", "exit:wan1", true],
  ]);
  expect(links(model()).some((l) => l.draft && l.conn.destination === 1)).toBe(false);
});

test("refusals", () => {
  const m = model();
  const d1 = entry(m, 1);
  // Destination 1 goes through vpn1 only; destination 4 through the WAN.
  expect(linkRefusal(m, d1, { destination: 1, group: 2 })).toBeNull();
  expect(linkRefusal(m, d1, { destination: 1, exit: "vpn2" })).toBeNull();
  expect(linkRefusal(m, d1, { destination: 1, group: 1 })).toBe("map.refuse.duplicate");
  expect(linkRefusal(m, d1, { destination: 1, exit: "vpn1" })).toBe("map.refuse.duplicate");
  expect(linkRefusal(m, d1, { destination: 1, exit: "wan1" })).toBe("map.refuse.wanSecond");
  expect(linkRefusal(m, entry(m, 4), { destination: 4, exit: "vpn1" })).toBe("map.refuse.vpnToWan");
  // A WAN to a destination without an exit is fine.
  applied(m, 1).exits = [];
  expect(linkRefusal(m, d1, { destination: 1, exit: "wan1" })).toBeNull();

  applied(m, 2).read_only = "rule-7";
  expect(linkRefusal(m, entry(m, 2), { destination: 2, group: 1 })).toBe("map.refuse.readOnly");
  entry(m, 3).draft = "Delete";
  expect(linkRefusal(m, entry(m, 3), { destination: 3, group: 2 })).toBe("map.refuse.deleted");
});

test("a_drop_links_a_group_or_an_exit_to_a_destination", () => {
  expect(connection("group:1", "destination:2")).toEqual({ destination: 2, group: 1 });
  expect(connection("destination:2", "exit:wg0")).toEqual({ destination: 2, exit: "wg0" });
  expect(connection("group:1", "exit:wg0")).toBeNull();
  expect(connection("exit:wg0", "destination:2")).toBeNull();
});

test("body_edits", () => {
  // withLink: the group joins, the exit goes last, a present link changes nothing.
  expect(withLink(body, { destination: 2, group: 3 })).toEqual({ ...body, groups: [1, 2, 3] });
  expect(withLink(body, { destination: 2, exit: "d" })).toEqual({ ...body, exits: ["a", "b", "c", "d"] });
  expect(withLink(body, { destination: 2, group: 1 })).toBeNull();
  expect(withLink(body, { destination: 2, exit: "a" })).toBeNull();

  expect(withoutLink(body, { destination: 2, group: 1 })).toEqual({ ...body, groups: [2] });
  expect(withoutLink(body, { destination: 2, exit: "b" })).toEqual({ ...body, exits: ["a", "c"] });
  expect(withoutLink(body, { destination: 2, group: 9 })).toBeNull();
  expect(withoutLink(body, { destination: 2, exit: "z" })).toBeNull();

  const at = { destination: 2 };
  expect(relinked(body, { ...at, exit: "b" }, { ...at, exit: "d" })).toEqual({ ...body, exits: ["a", "d", "c"] });
  expect(relinked(body, { ...at, group: 1 }, { ...at, group: 5 })).toEqual({ ...body, groups: [5, 2] });
  expect(relinked(body, { ...at, exit: "z" }, { ...at, exit: "d" })).toBeNull();
  expect(relinked(body, { ...at, exit: "a" }, { ...at, exit: "c" })).toBeNull();
  expect(relinked(body, { ...at, exit: "a" }, { ...at, exit: "a" })).toBeNull();
  expect(relinked(body, { ...at, group: 1 }, { ...at, exit: "d" })).toBeNull();

  expect(reordered(body, "c", 0)).toEqual({ ...body, exits: ["c", "a", "b"] });
  expect(reordered(body, "a", 2)).toEqual({ ...body, exits: ["b", "c", "a"] });
  expect(reordered(body, "a", 9)).toEqual({ ...body, exits: ["b", "c", "a"] });
  expect(reordered(body, "b", 1)).toBeNull();
  expect(reordered(body, "z", 0)).toBeNull();
  // Nothing is changed in place.
  expect(body).toEqual({ groups: [1, 2], exits: ["a", "b", "c"], enabled: true, kill_switch: false });
});

test("lit_by_card_and_link", () => {
  const m = model();
  const all = links(m);
  expect(litBy(null, all)).toBeNull();
  expect(linkKey({ destination: 5, group: 3 })).toBe("group:3>destination:5");
  expect(linkKey({ destination: 5, exit: "abc" })).toBe("destination:5>exit:abc");

  // Group 1 serves destinations 1, 3 and 5; only its own links shine.
  expect([...litBy({ kind: "card", key: "group:1" }, all)!].sort()).toEqual([
    "group:1>destination:1",
    "group:1>destination:3",
    "group:1>destination:5",
  ]);
  // A destination shines with its groups and its exits.
  expect([...litBy({ kind: "card", key: "destination:2" }, all)!].sort()).toEqual([
    "destination:2>exit:vpn1",
    "group:2>destination:2",
  ]);
  expect([...litBy({ kind: "link", link: { destination: 1, exit: "vpn1" } }, all)!]).toEqual(["destination:1>exit:vpn1"]);
});

test("copy_does_not_alias_input", () => {
  const c = copy(body);
  c.groups.push(9);
  c.exits.pop();
  expect(body.groups).toEqual([1, 2]);
  expect(body.exits).toEqual(["a", "b", "c"]);
});
