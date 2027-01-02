<script lang="ts">
  import { untrack } from "svelte";
  import * as realApi from "../lib/server/api";
  import { lang, t, type Key } from "../lib/i18n";
  import { flag } from "../lib/model/model";
  import type { Exit, IpCheckCode } from "../lib/server/types";
  import Button from "../ui/Button.svelte";

  interface Props {
    exit: Exit;
    api?: Pick<typeof realApi, "checkExitIp">;
    /** The check succeeded: re-read the model. */
    onchanged: () => Promise<boolean> | void;
    /** Another request of the host runs: the button waits. */
    disabled?: boolean;
    /** Tells the host a request runs. */
    onbusy?: (running: boolean) => void;
  }
  let { exit, api = realApi, onchanged, disabled = false, onbusy }: Props = $props();

  let running = $state(false);
  let error = $state<(() => string) | null>(null);

  // Another exit is selected: the old error is not about it (a running request keeps its outcome).
  $effect(() => {
    void exit.id;
    untrack(() => {
      if (!running) error = null;
    });
  });

  $effect(() => {
    onbusy?.(running);
    return () => onbusy?.(false);
  });

  const stamp = (seconds: number) => new Date(seconds * 1000).toLocaleString(lang.current);
  /** Every code of the type: a new code is a compile error until it is listed here. */
  const IP_ERRORS: Record<IpCheckCode, true> = { no_device: true, not_vpn: true, via_wan: true, timeout: true, failed: true };
  const isIpCheckCode = (code: string): code is IpCheckCode => Object.hasOwn(IP_ERRORS, code);
  const ipErrorKey = (code: string): Key => `exit.ipError.${isIpCheckCode(code) ? code : "failed"}`;

  /** The server stores the answer: after a success the model is read again. */
  async function check() {
    running = true;
    error = null;
    try {
      await api.checkExitIp(exit.id);
      await onchanged();
    } catch (e) {
      error =
        e instanceof realApi.ApiError && e.status === 422 ? () => t(ipErrorKey(e.code)) : () => realApi.errorText(e);
    } finally {
      running = false;
    }
  }
</script>

<div class="ip" data-testid="public-ip">
  <h3>{t("exit.publicIp")}</h3>
  {#if exit.ip_info}
    {const info = $derived(exit.ip_info)}
    <p>{[flag(info.country_iso), info.ip].filter(Boolean).join(" ")}</p>
    <p class="hint">{[info.country, info.city, info.asn_org].filter(Boolean).join(", ")}</p>
    <p class="hint">{t("exit.ipChecked", { when: stamp(info.checked_at) })}</p>
  {:else}
    <p class="hint">{t("exit.ipNone")}</p>
  {/if}
  <Button disabled={disabled} busy={running} onclick={check}>{t("exit.ipCheck")}</Button>
  {#if error}<p class="error" role="alert">{error()}</p>{/if}
</div>

<style>
  .ip {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  h3 {
    margin: 0;
    font-size: var(--text-size-md);
  }
  p {
    margin: 0;
    font-size: var(--text-size-md);
  }
  .hint {
    font-size: var(--text-size-base);
    color: var(--muted);
  }
  .error {
    color: var(--danger);
  }
</style>
