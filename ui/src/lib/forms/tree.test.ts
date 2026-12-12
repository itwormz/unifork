import { expect, test } from "vitest";
import { model } from "../../../tests/fixtures/model";
import { matches, shownOpen, tree } from "./tree";

test("tree_groups_clients_by_network", () => {
  const nodes = tree(model());
  expect(nodes.map((n) => n.network?.id ?? null)).toEqual(["dmz", "guest", "iot", "lan", null]);
  const lan = nodes.find((n) => n.network?.id === "lan")!;
  expect(lan.devices.map((c) => c.name)).toEqual(["Laptop", "Pixel"]);
  expect(nodes.find((n) => n.network?.id === "dmz")!.devices).toEqual([]);
  expect(nodes[4].devices.map((c) => c.name)).toEqual(["Printer"]);
  // A client of a network the router no longer lists is not lost.
  const m = model();
  m.clients[0].network = "gone";
  expect(tree(m).at(-1)!.devices.map((c) => c.name)).toContain("Pixel");
});

test("search_opens_matching_networks", () => {
  const nodes = tree(model());
  expect([...shownOpen(nodes, "")]).toEqual([]);
  expect([...shownOpen(nodes, "CAMERA")]).toEqual(["iot"]);
  expect([...shownOpen(nodes, "192.0.2.")].sort()).toEqual(["lan"]);
  expect([...shownOpen(nodes, "02:00:00:00:00:05")]).toEqual([""]);
  expect([...shownOpen(nodes, "nothing")]).toEqual([]);
  const c = model().clients[0];
  expect(matches(c, "pIx")).toBe(true);
  expect(matches(c, "020000000001")).toBe(true);
  expect(matches(c, "zzz")).toBe(false);
});
