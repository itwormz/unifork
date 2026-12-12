import { expect, test } from "vitest";
import { edgePath, edgePoint, linkSpots, rectWithin, SPOT } from "./edges";

test("edge_path_is_horizontal_bezier", () => {
  const d = edgePath({ x: 0, y: 0, w: 100, h: 40 }, { x: 300, y: 100, w: 80, h: 20 });
  // Starts mid right edge, ends mid left edge; both control points share
  // the y of their end, so the curve leaves and enters horizontally.
  expect(d).toBe("M 100 20 C 200 20 200 110 300 110");
});

test("edge_path_keeps_a_bend_when_cards_are_close", () => {
  const d = edgePath({ x: 0, y: 0, w: 100, h: 40 }, { x: 110, y: 0, w: 100, h: 40 });
  expect(d).toBe("M 100 20 C 124 20 86 20 110 20");
});

test("edge_path_rounds_to_tenths", () => {
  expect(edgePath({ x: 0.04, y: 0, w: 10, h: 1 / 3 }, { x: 100, y: 0, w: 1, h: 1 })).toBe(
    "M 10 0.2 C 55 0.2 55 0.5 100 0.5",
  );
});

test("rect_within_is_relative_to_the_board", () => {
  expect(rectWithin({ left: 30, top: 50, width: 10, height: 20 }, { left: 10, top: 20 })).toEqual({
    x: 20,
    y: 30,
    w: 10,
    h: 20,
  });
});

test("edge_point_walks_the_arrow_from_card_to_card", () => {
  const [a, b] = [{ x: 0, y: 0, w: 100, h: 40 }, { x: 300, y: 100, w: 80, h: 20 }];
  expect(edgePoint(a, b, 0)).toEqual({ x: 100, y: 20 });
  expect(edgePoint(a, b, 1)).toEqual({ x: 300, y: 110 });
  // The middle of a symmetric curve is the middle of its ends.
  expect(edgePoint(a, b, 0.5)).toEqual({ x: 200, y: 65 });
});

test("link_parts_clear_each_other_at_the_smallest_gap", () => {
  const gap = 96;
  const dist = (a: { x: number; y: number }, b: { x: number; y: number }) => Math.hypot(a.x - b.x, a.y - b.y);
  for (const dy of [0, 20, 200]) {
    const [a, b] = [{ x: 0, y: 0, w: 200, h: 50 }, { x: 200 + gap, y: dy, w: 200, h: 50 }];
    const exit = linkSpots(a, b, true);
    const group = linkSpots(a, b, false);
    expect(dist(exit.middle, exit.shieldAt)).toBeGreaterThanOrEqual(SPOT.trash + SPOT.shield);
    expect(dist(exit.middle, exit.handle)).toBeGreaterThanOrEqual(SPOT.trash + SPOT.handle);
    expect(dist(exit.shieldAt, exit.handle)).toBeGreaterThanOrEqual(SPOT.shield + SPOT.handle);
    expect(dist(exit.orderAt, exit.handle)).toBeGreaterThanOrEqual(SPOT.badge + SPOT.handle);
    expect(dist(exit.orderAt, exit.middle)).toBeGreaterThanOrEqual(SPOT.badge + SPOT.trash);
    expect(dist(exit.orderAt, exit.shieldAt)).toBeGreaterThanOrEqual(SPOT.badge + SPOT.shield);
    expect(dist(group.middle, group.handle)).toBeGreaterThanOrEqual(SPOT.trash + SPOT.handle);
  }
});
