import { t } from "../i18n";
import { toast } from "./toast.svelte";

const KONAMI = ["arrowup", "arrowup", "arrowdown", "arrowdown", "arrowleft", "arrowright", "arrowleft", "arrowright", "b", "a"];
const TOAST_DURATION = 5000;

export class SpaghettiMode {
  active = $state(false);
  eaten = $state(0);
  total = $state(0);
  #clicks = 0;
  #lastClick = -Infinity;
  #position = 0;
  #dismissToast?: () => void;

  reset = () => {
    this.active = false;
    this.eaten = this.total = 0;
    this.#clicks = this.#position = 0;
  };

  #say(key: "spaghetti.start" | "spaghetti.done") {
    this.#dismissToast?.();
    this.#dismissToast = toast(t(key), TOAST_DURATION);
  }

  #toggle() {
    if (this.active) this.reset();
    else {
      this.active = true;
      this.#say("spaghetti.start");
    }
  }

  logo = () => {
    const now = performance.now();
    this.#clicks = now - this.#lastClick >= 1500 ? 1 : this.#clicks + 1;
    this.#lastClick = now;
    if (this.#clicks === 7) {
      this.#clicks = 0;
      this.#toggle();
    }
  };

  key(e: KeyboardEvent) {
    if (this.active && e.key === "Escape") {
      e.preventDefault();
      this.reset();
      return;
    }
    const target = e.target instanceof Element ? e.target : document.activeElement;
    const editable = target?.closest("[contenteditable]");
    if (target?.closest("input, textarea") || (editable && editable.getAttribute("contenteditable") !== "false")) return;
    if (e.repeat || e.altKey || e.ctrlKey || e.metaKey || e.defaultPrevented) return;
    const key = e.key.toLowerCase();
    if (key === KONAMI[this.#position]) this.#position++;
    else if (key === KONAMI[0]) this.#position = this.#position === 2 ? 2 : 1;
    else this.#position = 0;
    if (this.#position === KONAMI.length) {
      this.#position = 0;
      this.#toggle();
    }
  }

  progress = (eaten: number, total: number, finished: boolean) => {
    if (!this.active) return;
    this.eaten = eaten;
    this.total = total;
    if (finished) {
      this.reset();
      this.#say("spaghetti.done");
    }
  };
}
