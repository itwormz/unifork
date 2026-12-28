// Tests read the Russian texts: every test starts in Russian.

import { beforeEach } from "vitest";
import { lang } from "./lib/i18n";

beforeEach(() => lang.set("ru"));

// jsdom has no modal dialogs: open and close by the `open` attribute, as browsers do.
const dialogProto: Partial<HTMLDialogElement> = HTMLDialogElement.prototype;
if (!dialogProto.showModal) {
  Object.defineProperty(HTMLDialogElement.prototype, "open", {
    get(this: HTMLDialogElement) {
      return this.hasAttribute("open");
    },
    set(this: HTMLDialogElement, value: boolean) {
      this.toggleAttribute("open", value);
    },
  });
  HTMLDialogElement.prototype.showModal = function (this: HTMLDialogElement) {
    this.open = true;
  };
  HTMLDialogElement.prototype.close = function (this: HTMLDialogElement) {
    if (!this.open) return;
    this.open = false;
    this.dispatchEvent(new Event("close"));
  };
}
