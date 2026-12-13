import type { Model, Overlap } from "../../src/lib/server/types";
import { model } from "./model";

/**
 * «Офис» (1) now comes from a group naming Laptop as a device, «Видео» (3)
 * from «Телефоны», whose network LAN holds Laptop: both catch Laptop's
 * traffic to video.example.com, «Офис» through «Рабочий», «Видео» through Backup.
 */
export function overlapping(change: Partial<Overlap> = {}): Model {
  const m = model();
  m.groups.push({ applied: { id: 9, name: "Mac", members: { Some: { networks: [], devices: ["02:00:00:00:00:02"] } } }, draft: null });
  m.destinations[0].applied!.groups = [9];
  m.overlaps = [
    {
      a: 1,
      b: 3,
      who: [{ device: "02:00:00:00:00:02" }],
      domains: ["video.example.com"],
      addresses: [],
      everything: false,
      winner: 1,
      winner_exit: "vpn1",
      why: "device_over_network",
      ...change,
    },
  ];
  return m;
}
