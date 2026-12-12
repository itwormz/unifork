import { expect, test } from "vitest";
import { NARROW_PX, insertIndex, narrow } from "./drag";
import { columnOf, type Column } from "../model/model";

test("insert_index_counts_cards_above_the_pointer", () => {
  const slots = [0, 50, 100].map((y) => ({ x: 0, y, w: 100, h: 40 }));
  expect(insertIndex(5, slots)).toBe(0);
  expect(insertIndex(30, slots)).toBe(1);
  expect(insertIndex(500, slots)).toBe(3);
});

test("narrow_at_900", () => {
  const was = window.innerWidth;
  try {
    expect(NARROW_PX).toBe(900);
    window.innerWidth = 900;
    expect(narrow()).toBe(true);
    window.innerWidth = 901;
    expect(narrow()).toBe(false);
  } finally {
    window.innerWidth = was;
  }
});
