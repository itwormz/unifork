<script lang="ts">
  interface Props {
    /** The flag of a language the interface speaks. */
    code: "ru" | "en";
  }
  let { code }: Props = $props();
</script>

<!-- Decorative: the option's text names the language. -->
<svg class="flag" viewBox="0 0 60 40" width="18" height="12" aria-hidden="true">
  {#if code === "ru"}
    <rect width="60" height="40" fill="#fff" />
    <rect y="13.33" width="60" height="13.34" fill="#0039a6" />
    <rect y="26.67" width="60" height="13.33" fill="#d52b1e" />
  {:else}
    <clipPath id="flag-gb"><rect width="60" height="40" /></clipPath>
    <g clip-path="url(#flag-gb)">
      <rect width="60" height="40" fill="#012169" />
      <path d="M0 0L60 40M60 0L0 40" stroke="#fff" stroke-width="8" />
      <path d="M0 0L60 40M60 0L0 40" stroke="#c8102e" stroke-width="3" />
      <path d="M30 0v40M0 20h60" stroke="#fff" stroke-width="12" />
      <path d="M30 0v40M0 20h60" stroke="#c8102e" stroke-width="7" />
    </g>
  {/if}
</svg>

<style>
  .flag {
    flex: none;
    border-radius: var(--radius-flag);
    box-shadow: 0 0 0 1px var(--line);
  }
</style>
