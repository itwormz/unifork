<script lang="ts">
  import { t } from "../lib/i18n";

  /** The router answers, but the last read is older than this. */
  const STALE_AFTER_S = 60;

  interface Props {
    online: boolean;
    /** Seconds since the router was last read; `null` before the first read. */
    age: number | null;
  }
  let { online, age }: Props = $props();

  const state = $derived(!online ? "offline" : age !== null && age > STALE_AFTER_S ? "stale" : "ok");
  const text = $derived(t(`top.status.${state}`));
  const title = $derived(age === null ? text : t("top.status.age", { age }));
</script>

<!-- Fixed width, state only: the seconds live in the hint, so the bar never moves. -->
<span class="pill {state}" {title}>
  <span class="dot" aria-hidden="true"></span>
  <span class="text">{text}</span>
</span>

<style>
  .pill {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    flex: none;
    width: calc(15ch + 32px);
    height: 24px;
    padding: 0 8px;
    border-radius: var(--radius-full);
    background: var(--seg);
    color: var(--text);
    font-size: var(--text-size-sm);
    white-space: nowrap;
  }
  .dot {
    flex: none;
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--ok);
  }
  .stale .dot {
    background: var(--warning);
  }
  .offline .dot {
    background: var(--danger);
  }
  .text {
    overflow: hidden;
    text-overflow: ellipsis;
  }
  /* Narrow: the dot alone; the text stays for screen readers. */
  @media (max-width: 900px) {
    .pill {
      width: 24px;
      padding: 0;
      justify-content: center;
      background: transparent;
    }
    .text {
      position: absolute;
      width: 1px;
      height: 1px;
      overflow: hidden;
      clip-path: inset(50%);
    }
  }
</style>
