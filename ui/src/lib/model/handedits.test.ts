import { expect, test } from "vitest";
import { EDIT, handEdited } from "../../../tests/fixtures/handedit";
import { overlapping } from "../../../tests/fixtures/overlap";
import { model } from "../../../tests/fixtures/model";
import { columns } from "./model";
import { handEdits, named, routerLine, shown } from "./handedits";

test("hand_edits_are_listed_by_card_key", () => {
  expect(handEdits(model())).toEqual([]);
  expect(handEdits(handEdited())).toEqual([{ key: "destination:3", title: "Видео" }]);
});

test("a_host_is_shown_without_its_prefix_length", () => {
  expect(shown("203.0.113.9/32")).toBe("203.0.113.9");
  expect(shown("2001:db8::1/128")).toBe("2001:db8::1");
  expect(shown("203.0.113.0/24")).toBe("203.0.113.0/24");
  expect(shown("2001:db8::/32")).toBe("2001:db8::/32");
});

test("long_lists_name_three_and_count_the_rest", () => {
  const values = ["192.0.2.1/32", "192.0.2.2/32", "192.0.2.3/32", "192.0.2.4/32"];
  expect(named(values, 12)).toBe("192.0.2.1, 192.0.2.2, 192.0.2.3 и ещё 9");
  expect(named(values.slice(0, 2), 2)).toBe("192.0.2.1, 192.0.2.2");
});

test("router_line_tells_what_was_added_and_removed", () => {
  expect(routerLine(EDIT)).toBe("5 IP — добавлено: 203.0.113.9");
  expect(routerLine({ ...EDIT, removed: ["192.0.2.1/32"], removed_count: 1 })).toBe(
    "5 IP — добавлено: 203.0.113.9; убрано: 192.0.2.1",
  );
});

test("a_hand_edited_card_shows_its_alert_before_the_overlap", () => {
  const cards = columns(handEdited(overlapping())).where;
  expect(cards.find((c) => c.key === "destination:3")!.alerts).toEqual(["изменено вручную", "пересечение"]);
  expect(cards.find((c) => c.key === "destination:1")!.alerts).toEqual(["пересечение"]);
});
