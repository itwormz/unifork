import { expect, test } from "vitest";
import { NARROW_PX } from "./drag";

// Breakpoints that legitimately differ from NARROW_PX, with the reason.
const OTHER: Record<number, string> = {};

// Every stylesheet and component under src, read as text at build time
// (the project has no node typings, so no node:fs).
const sources = import.meta.glob<string>("/src/**/*.{svelte,css}", {
  query: "?raw",
  import: "default",
  eager: true,
});

test("every_max_width_media_query_matches_narrow_px", () => {
  const found: { file: string; px: number }[] = [];
  for (const [file, text] of Object.entries(sources)) {
    for (const m of text.matchAll(/max-width:\s*(\d+)px/g)) {
      found.push({ file, px: Number(m[1]) });
    }
  }
  expect(found.length).toBeGreaterThan(0);
  const stray = found.filter((f) => f.px !== NARROW_PX && !(f.px in OTHER));
  expect(stray).toEqual([]);
});
