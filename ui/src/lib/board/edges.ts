// Geometry of the map's arrows, in board coordinates.

export type Rect = { x: number; y: number; w: number; h: number };

/** Shortest horizontal reach of a control point, so close cards still bend. */
const MIN_BEND = 24;

const round = (n: number) => Math.round(n * 10) / 10;

/**
 * SVG path from the middle of `from`'s right edge to the middle of `to`'s
 * left edge: a cubic Bézier whose tangents at both ends are horizontal.
 */
export function edgePath(from: Rect, to: Rect): string {
  const p = anchors(from, to).map(round);
  return `M ${p[0]} ${p[1]} C ${p[2]} ${p[3]} ${p[4]} ${p[5]} ${p[6]} ${p[7]}`;
}

/** The four points of the curve: start, two controls, end. */
function anchors(from: Rect, to: Rect): number[] {
  const x1 = from.x + from.w;
  const y1 = from.y + from.h / 2;
  const x2 = to.x;
  const y2 = to.y + to.h / 2;
  const bend = Math.max(MIN_BEND, Math.abs(x2 - x1) / 2);
  return [x1, y1, x1 + bend, y1, x2 - bend, y2, x2, y2];
}

/** The point of the arrow `edgePath(from, to)` at `t` (0 at `from`, 1 at `to`). */
export function edgePoint(from: Rect, to: Rect, t: number): { x: number; y: number } {
  const p = anchors(from, to);
  const [a, b, c, d] = [(1 - t) ** 3, 3 * (1 - t) ** 2 * t, 3 * (1 - t) * t ** 2, t ** 3];
  return { x: round(a * p[0] + b * p[2] + c * p[4] + d * p[6]), y: round(a * p[1] + b * p[3] + c * p[5] + d * p[7]) };
}

/** A client rect relative to the top-left corner of the board. */
export function rectWithin(
  inner: { left: number; top: number; width: number; height: number },
  board: { left: number; top: number },
): Rect {
  return { x: inner.left - board.left, y: inner.top - board.top, w: inner.width, h: inner.height };
}

/** Radii of what sits on an arrow, in px. */
export const SPOT = { trash: 12, shield: 10, handle: 5, badge: 9 };

type Spot = { x: number; y: number };

/** The point `px` along the arrow from `from` (from `to` when negative). */
export function edgeAlong(from: Rect, to: Rect, px: number): Spot {
  const steps = 96;
  const pts = Array.from({ length: steps + 1 }, (_, i) => edgePoint(from, to, i / steps));
  const len = pts.slice(1).reduce((n, p, i) => n + Math.hypot(p.x - pts[i].x, p.y - pts[i].y), 0);
  let want = Math.min(Math.max(px < 0 ? len + px : px, 0), len);
  for (let i = 1; i < pts.length; i++) {
    const d = Math.hypot(pts[i].x - pts[i - 1].x, pts[i].y - pts[i - 1].y);
    if (want <= d || i === pts.length - 1) {
      const k = d === 0 ? 0 : want / d;
      return { x: round(pts[i - 1].x + (pts[i].x - pts[i - 1].x) * k), y: round(pts[i - 1].y + (pts[i].y - pts[i - 1].y) * k) };
    }
    want -= d;
  }
  return pts[steps];
}

/**
 * Where the parts of a link sit, by distance in px so they clear each other
 * on the shortest arrow: the trash in the middle, the shield 22 px from the
 * destination, the handle 10 px from its own card (the group of a
 * group-to-destination link, the exit of a destination-to-exit one), the
 * order number beside the handle.
 */
export function linkSpots(from: Rect, to: Rect, exit: boolean) {
  return {
    middle: edgePoint(from, to, 0.5),
    handle: edgeAlong(from, to, exit ? -10 : 10),
    shieldAt: edgeAlong(from, to, 22),
    orderAt: edgeAlong(from, to, -26),
  };
}
