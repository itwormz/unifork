import { expect, test } from "vitest";
import { overlapping } from "../../../tests/fixtures/overlap";
import { lang } from "../i18n";
import { columns } from "./model";
import { goesLine, planLine, whatLine, whoLine } from "./overlaps";

test("overlap_names_who_and_how_each_side_catches_them", () => {
  const m = overlapping();
  const [o] = m.overlaps;
  expect(whoLine(m, o, 3)).toBe("Laptop — здесь через сеть LAN, там как устройство");
  expect(whoLine(m, o, 1)).toBe("Laptop — здесь как устройство, там через сеть LAN");
  expect(whatLine(o)).toBe("video.example.com");
  expect(goesLine(m, o)).toBe("«Офис» → Рабочий: правило для устройства обычно важнее правила для сети");
});

test("overlap_plan_line_says_here_or_there", () => {
  const m = overlapping();
  const [o] = m.overlaps;
  expect(planLine(m, o, 1)).toBe(
    "Пересечётся с «Видео»: трафик Laptop к video.example.com, вероятно, пойдёт сюда, через Рабочий. Порядок правил UniFi не гарантирован.",
  );
  expect(planLine(m, o, 3)).toContain("вероятно, пойдёт туда, через Рабочий");
});

test("the_winner_goes_through_the_exit_the_server_forecast", () => {
  const m = overlapping({ winner_exit: "vpn2" });
  // The destination lists «Рабочий» and was last written there: the forecast still says Backup.
  m.destinations[0].active_exit = "vpn1";
  expect(goesLine(m, m.overlaps[0])).toContain("→ Backup");
  expect(planLine(m, m.overlaps[0], 1)).toContain("через Backup");
});

test("a_device_in_a_rule_for_all_devices_is_caught_through_all", () => {
  const m = overlapping();
  m.groups.push({ applied: { id: 10, name: "Все", members: "All" }, draft: null });
  m.destinations[0].applied!.groups = [9, 10];
  expect(whoLine(m, m.overlaps[0], 1)).toBe("Laptop — здесь через «все устройства», там через сеть LAN");
});

test("equal_rules_are_not_forecast", () => {
  const m = overlapping({ who: [{ network: "lan" }], winner: null, why: null });
  const [o] = m.overlaps;
  expect(goesLine(m, o)).toBe("не известно заранее: правила одинаково конкретны, выбирает роутер — обычно то, что создано раньше");
  expect(planLine(m, o, 1)).toBe("Пересечётся с «Видео»: куда пойдёт трафик сети LAN к video.example.com, решает роутер.");
  lang.set("en");
  expect(goesLine(m, o)).toBe("not known in advance: the rules are equally specific; the router picks, usually the one created first");
});

test("rules_that_each_win_for_some_are_not_called_equal", () => {
  const m = overlapping({ who: [{ network: "lan" }, { device: "02:00:00:00:00:0a" }], winner: null, why: "split" });
  lang.set("en");
  expect(goesLine(m, m.overlaps[0])).toBe("not known in advance: each rule is the more specific one for some of them");
});

test("one_winner_by_several_reasons_says_so", () => {
  const m = overlapping({ why: "mixed" });
  lang.set("en");
  expect(goesLine(m, m.overlaps[0])).toBe("\"Офис\" → Рабочий: it is the more specific rule for each of them");
});

test("overlap_lists_are_cut_after_three", () => {
  const m = overlapping({ domains: ["a.example", "b.example", "c.example", "d.example"], addresses: ["192.0.2.9"], everything: false });
  expect(whatLine(m.overlaps[0])).toBe("a.example, b.example, c.example и ещё 2");
  expect(whatLine({ ...m.overlaps[0], everything: true })).toBe("весь трафик");
});

test("both_overlapping_cards_carry_the_alert", () => {
  const where = columns(overlapping()).where;
  const alerts = Object.fromEntries(where.map((c) => [c.key, c.alerts]));
  expect(alerts["destination:1"]).toEqual(["пересечение"]);
  expect(alerts["destination:3"]).toEqual(["пересечение"]);
  expect(alerts["destination:2"]).toEqual([]);
});
