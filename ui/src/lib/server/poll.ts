import { getModel } from "./api";
import type { Model } from "./types";

export interface Poller {
  /** Reads the model now, e.g. right after an edit; `true` once the new model is handed over. */
  refresh(): Promise<boolean>;
  /** When this poller last got the model, in milliseconds; `null` before the first success. */
  lastSuccess(): number | null;
  /** Whole seconds since this poller's last success; `null` before the first one. */
  secondsSinceSuccess(): number | null;
  stop(): void;
}

/** Reads the model at once and then every `intervalMs`. */
export function startPolling(
  onModel: (model: Model) => void,
  onError: (error: unknown) => void,
  intervalMs = 60000,
): Poller {
  let lastOk: number | null = null;
  let stopped = false;
  let queue: Promise<boolean> = Promise.resolve(true);

  const read = async (): Promise<boolean> => {
    try {
      const model = await getModel();
      if (stopped) return false;
      lastOk = Date.now();
      onModel(model);
      return true;
    } catch (error) {
      if (!stopped) onError(error);
      return false;
    }
  };
  // Reads run one after another, so a read asked for after an edit never
  // reuses a response that was already in flight.
  const refresh = () => (queue = queue.then(read));

  void refresh();
  const timer = setInterval(() => void refresh(), intervalMs);
  return {
    refresh,
    lastSuccess: () => lastOk,
    secondsSinceSuccess: () => (lastOk === null ? null : Math.max(0, Math.floor((Date.now() - lastOk) / 1000))),
    stop() {
      stopped = true;
      clearInterval(timer);
    },
  };
}
