// Tests read the Russian texts: every test starts in Russian.

import { beforeEach } from "vitest";
import { lang } from "./lib/i18n";

beforeEach(() => lang.set("ru"));

// jsdom has no popovers: showing and hiding only mark the element, tests check what is inside.
const popoverProto: Partial<HTMLElement> = HTMLElement.prototype;
if (!popoverProto.showPopover) {
  HTMLElement.prototype.showPopover = function (this: HTMLElement) {
    this.dataset.shown = "";
  };
  HTMLElement.prototype.hidePopover = function (this: HTMLElement) {
    delete this.dataset.shown;
  };
}
// jsdom does not measure, so nothing ever resizes.
globalThis.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

// jsdom hides every popover, open or not: a shown one is visible, as in a browser.
const shownPopover = document.createElement("style");
shownPopover.textContent = "[popover][data-shown] { display: block; }";
document.head.append(shownPopover);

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
