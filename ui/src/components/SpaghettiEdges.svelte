<script lang="ts">
  import { untrack } from "svelte";
  import { SvelteMap } from "svelte/reactivity";
  import { edgePoint } from "../lib/board/edges";
  import { noodlePath, strand, TWIRL_MS, YUM_MS, type NoodleRoute } from "../lib/board/noodles";
  import { t } from "../lib/i18n";

  let { routes, onprogress }: {
    routes: NoodleRoute[];
    onprogress: (eaten: number, total: number, finished: boolean) => void;
  } = $props();

  type Bite = { x: number; y: number; start: number; eaten: boolean; pop: boolean };
  const bites = new SvelteMap<string, Bite>();
  const timers = new Set<ReturnType<typeof setTimeout>>();
  const motion = typeof matchMedia === "function" ? matchMedia("(prefers-reduced-motion: reduce)") : undefined;
  let still = $state(motion?.matches ?? false);
  let frame = $state(0);
  const phase = $derived(still ? 0 : frame * 0.0036);

  $effect(() => {
    const changed = () => (still = motion!.matches);
    motion?.addEventListener?.("change", changed);
    return () => motion?.removeEventListener?.("change", changed);
  });

  $effect(() => {
    if (still) return;
    let id: number;
    const animate = (now: number) => {
      frame = now;
      id = requestAnimationFrame(animate);
    };
    id = requestAnimationFrame(animate);
    return () => cancelAnimationFrame(id);
  });

  $effect(() => () => {
    for (const timer of timers) clearTimeout(timer);
  });

  $effect(() => {
    const total = routes.length;
    const eaten = routes.filter(({ id }) => bites.get(id)?.eaten).length;
    const popping = [...bites.values()].some((bite) => bite.pop);
    untrack(() => onprogress(eaten, total, eaten > 0 && eaten === total && !popping));
  });

  function after(ms: number, action: () => void) {
    const timer = setTimeout(() => {
      timers.delete(timer);
      action();
    }, ms);
    timers.add(timer);
  }

  function eat(route: NoodleRoute, e: MouseEvent | KeyboardEvent) {
    e.stopPropagation();
    if (bites.has(route.id)) return;
    const center = edgePoint(route.from, route.to, 0.5);
    const box = (e.currentTarget as SVGGElement).ownerSVGElement!.getBoundingClientRect();
    const spot = e instanceof MouseEvent && e.detail > 0
      ? { x: e.clientX - box.left, y: e.clientY - box.top }
      : center;
    const bite = { ...spot, start: performance.now(), eaten: false, pop: false };
    const finish = () => {
      bites.set(route.id, { ...bite, eaten: true, pop: true });
      after(YUM_MS, () => bites.set(route.id, { ...bite, eaten: true }));
    };
    if (still) finish();
    else {
      bites.set(route.id, bite);
      after(TWIRL_MS, finish);
    }
  }
</script>

{#each routes as route, index (route.id)}
  {const bite = $derived(bites.get(route.id))}
  {const center = $derived(edgePoint(route.from, route.to, 0.5))}
  {#if !bite?.eaten}
    <g class={{ wobbling: !still && !bite, twirling: !still && !!bite }}>
      {#snippet strands(hit: boolean)}
        {#each [0, 1] as strandIndex}
          {const points = $derived(strand(route, index, strandIndex, phase))}
          {const progress = $derived(bite ? Math.max(0, Math.min(1, (frame - bite.start) / TWIRL_MS)) : 0)}
          {const d = $derived(noodlePath(points, bite, progress))}
          <path class="rim" {d} />
          <path class="noodle" {d} />
          {#if hit}<path class="noodle-hit" {d} />{/if}
        {/each}
      {/snippet}
      {#if bite}
        {@render strands(false)}
      {:else}
        <g
          role="button"
          tabindex="0"
          aria-label={t("spaghetti.eat")}
          onclick={(e) => eat(route, e)}
          onkeydown={(e) => {
            if (e.key !== "Enter" && e.key !== " ") return;
            e.preventDefault();
            eat(route, e);
          }}
        >
          {@render strands(true)}
        </g>
      {/if}
      {#if index % 3 === 0 && !bite}
        <circle class="meatball" cx={center.x} cy={center.y} r="7" />
        <ellipse class="basil" cx={center.x + 6} cy={center.y - 6} rx="4" ry="2.2" transform="rotate(-30 {center.x + 6} {center.y - 6})" />
      {/if}
    </g>
  {/if}
{/each}
{#each [...bites] as [id, bite] (id)}
  {#if bite.pop}
    <text class={["yum", { popping: !still }]} x={bite.x} y={bite.y - 18}>{t("spaghetti.yum")}</text>
  {/if}
{/each}

<style>
  .rim, .noodle, .noodle-hit {
    fill: none;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
  .rim {
    stroke: light-dark(#c8913a, #b07a2c);
    stroke-width: 7;
  }
  .noodle {
    stroke: #f2c66d;
    stroke-width: 4.5;
  }
  .noodle-hit {
    stroke: transparent;
    stroke-width: 22;
    pointer-events: stroke;
    cursor: url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='32' height='32' viewBox='0 0 32 32'%3E%3Cpath fill='none' stroke='%23c0c6cc' stroke-width='2.2' stroke-linecap='round' d='M6 3v8M10 3v8M14 3v8M4 3v8a6 6 0 0 0 12 0V3M10 17v13'/%3E%3C/svg%3E") 10 4, pointer;
  }
  g:focus-visible { outline: none; }
  g:focus-visible .noodle-hit {
    stroke: var(--accent);
    stroke-opacity: 0.35;
  }
  .meatball {
    fill: #8a3b22;
    stroke: #5e2614;
    stroke-width: 1.5;
  }
  .basil {
    fill: #3f9a4a;
  }
  .yum {
    fill: var(--text);
    font: 600 var(--text-size-base) system-ui, sans-serif;
    text-anchor: middle;
  }
  .popping {
    animation: pop 900ms linear forwards;
  }
  @keyframes pop {
    to { transform: translateY(-22px); opacity: 0; }
  }
</style>
