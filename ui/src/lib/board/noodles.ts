import { edgePoint, type Rect } from "./edges";

export type NoodleRoute = { id: string; from: Rect; to: Rect };
type Point = { x: number; y: number };

export const TWIRL_MS = 800;
export const YUM_MS = 900;

export function strand(route: NoodleRoute, index: number, strand: number, phase: number): Point[] {
  return Array.from({ length: 49 }, (_, k) => {
    const t = k / 48;
    const { x, y } = edgePoint(route.from, route.to, t);
    const ahead = edgePoint(route.from, route.to, Math.min(1, t + 0.01));
    const dx = ahead.x - x;
    const dy = ahead.y - y;
    const length = Math.hypot(dx, dy) || 1;
    const amplitude = (5 + 2 * strand) * Math.sin(Math.PI * t);
    const wave = amplitude * Math.sin(t * Math.PI * (7 + strand * 2) + phase * (strand ? -1 : 1) + index);
    return { x: x - dy * wave / length, y: y + dx * wave / length };
  });
}

export function noodlePath(points: Point[], fork?: Point, progress = 0): string {
  const ease = progress ** 2 * (3 - 2 * progress);
  return points.map(({ x, y }, k) => {
    if (fork) {
      const angle = k * 0.55 + progress * 14;
      const radius = (2 + 14 * k / points.length) * (1 - progress) + 2;
      x += (fork.x + radius * Math.cos(angle) - x) * ease;
      y += (fork.y + radius * Math.sin(angle) - y) * ease;
    }
    return `${k ? "L" : "M"}${x.toFixed(1)} ${y.toFixed(1)}`;
  }).join(" ");
}
