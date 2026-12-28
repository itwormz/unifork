<script lang="ts" module>
  export type Name =
    | "map"
    | "journal"
    | "settings"
    | "logout"
    | "sun"
    | "moon"
    | "monitor"
    | "close"
    | "chevron"
    | "info"
    | "grip"
    | "menu"
    | "check"
    | "up"
    | "down"
    | "warning"
    | "reset";
</script>

<script lang="ts">
  interface Props {
    name: Name;
    size?: number;
  }
  let { name, size = 20 }: Props = $props();

  // Own line drawings on a 20 px grid.
  const PATHS: Record<Name, string> = {
    map: "M3 4h5v5H3zM12 4h5v5h-5zM3 12h5v4H3zM12 12h5v4h-5zM8 6.5h4M5.5 9v3M14.5 9v3",
    // A notebook: a cover with a spine and three ruled lines.
    journal: "M4.5 3h11a1.5 1.5 0 0 1 1.5 1.5v11a1.5 1.5 0 0 1-1.5 1.5h-11zM7 3v14M10 7h4.5M10 10h4.5M10 13h3",
    // A gear: a rim with eight teeth and a centre hole.
    settings:
      "M10 4.5a5.5 5.5 0 1 0 0 11a5.5 5.5 0 1 0 0-11M10 7.8a2.2 2.2 0 1 0 0 4.4a2.2 2.2 0 1 0 0-4.4M10 2v2.5M10 15.5V18M2 10h2.5M15.5 10H18M4.6 4.6l1.7 1.7M13.7 13.7l1.7 1.7M4.6 15.4l1.7-1.7M13.7 6.3l1.7-1.7",
    logout: "M8 4H4.5v12H8M12 7l4 3l-4 3M7 10h9",
    sun: "M10 6.8a3.2 3.2 0 1 0 0 6.4a3.2 3.2 0 0 0 0-6.4zM10 2.5v2M10 15.5v2M2.5 10h2M15.5 10h2M4.7 4.7l1.4 1.4M13.9 13.9l1.4 1.4M4.7 15.3l1.4-1.4M13.9 6.1l1.4-1.4",
    moon: "M15.5 12.2A6.2 6.2 0 1 1 7.8 4.5a5 5 0 0 0 7.7 7.7",
    monitor: "M3 4.5h14v9.5H3zM7 17.5h6M10 14v3.5",
    close: "M5 5l10 10M15 5L5 15",
    chevron: "M5 8l5 5l5-5",
    info: "M10 2.8a7.2 7.2 0 1 0 0 14.4a7.2 7.2 0 0 0 0-14.4zM10 9v5M10 6.2v.1",
    grip: "M7.5 5v.1M12.5 5v.1M7.5 10v.1M12.5 10v.1M7.5 15v.1M12.5 15v.1",
    menu: "M3 5.5h14M3 10h14M3 14.5h14",
    check: "M4.5 10.5l3.5 3.5l7.5-8",
    up: "M5 12l5-5l5 5",
    down: "M5 8l5 5l5-5",
    // A warning triangle with an exclamation mark.
    warning: "M10 3l7.5 13h-15zM10 8v4M10 14.2v.1",
    // A circle turning back on itself, like ↺.
    reset: "M4 10a6 6 0 1 0 1.8-4.3M5.8 2.5v3.2H9",
  };
</script>

<svg
  width={size}
  height={size}
  viewBox="0 0 20 20"
  fill="none"
  stroke="currentColor"
  stroke-width="1.5"
  stroke-linecap="round"
  stroke-linejoin="round"
  aria-hidden="true"
  focusable="false"
>
  <path d={PATHS[name]} />
</svg>

<style>
  svg {
    flex: none;
    display: block;
  }
</style>
