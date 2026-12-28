import { fireEvent, render, screen, within } from "@testing-library/svelte";
import { flushSync, tick } from "svelte";
import { expect, test, vi } from "vitest";
import Confirm from "./Confirm.svelte";
import Toasts from "../ui/Toasts.svelte";
import { toast } from "../lib/shell/toast.svelte";

const props = () => ({ title: "Удалить?", lines: ["строка"], confirmLabel: "Удалить", onconfirm: vi.fn(), oncancel: vi.fn() });

test("confirm_focuses_cancel_on_open", async () => {
  render(Confirm, props());
  await tick();
  expect(document.activeElement).toBe(screen.getByRole("button", { name: "Отмена" }));
});

test("confirm_keeps_tab_inside", async () => {
  render(Confirm, props());
  await tick();
  const cancel = screen.getByRole("button", { name: "Отмена" });
  const confirm = screen.getByRole("button", { name: "Удалить" });
  confirm.focus();
  await fireEvent.keyDown(confirm, { key: "Tab" });
  expect(document.activeElement).toBe(cancel);
  cancel.focus();
  await fireEvent.keyDown(cancel, { key: "Tab", shiftKey: true });
  expect(document.activeElement).toBe(confirm);
});

test("confirm_opens_as_a_modal_dialog_above_the_drawer", async () => {
  const p = props();
  render(Confirm, p);
  await tick();
  // A modal <dialog> sits in the top layer, so no panel's z-index can cover it.
  const dialog = screen.getByRole("dialog", { name: "Удалить?" });
  expect(dialog).toBeInstanceOf(HTMLDialogElement);
  expect((dialog as HTMLDialogElement).open).toBe(true);
  await fireEvent(dialog, new Event("cancel", { cancelable: true }));
  expect(p.oncancel).toHaveBeenCalledOnce();
});

test("confirm_gives_the_focus_back_to_its_opener", async () => {
  const opener = document.createElement("button");
  document.body.append(opener);
  opener.focus();
  const { unmount } = render(Confirm, props());
  await tick();
  expect(document.activeElement).not.toBe(opener);
  unmount();
  expect(document.activeElement).toBe(opener);
  opener.remove();
});

// A modal dialog makes the rest of the page inert, so a toast outside it would not be read out.
function toastIn(text: string): HTMLElement | null {
  const shown = screen.queryAllByText(text);
  expect(shown.length).toBeLessThanOrEqual(1);
  if (!shown.length) return null;
  return shown[0].closest("dialog") ?? document.body;
}

test("a_toast_shows_inside_an_open_dialog", async () => {
  render(Toasts);
  render(Confirm, props());
  await tick();
  const dialog = screen.getByRole("dialog");
  expect(within(dialog).getByRole("status", { hidden: true }).dataset.shown).toBe("");
  const dismiss = toast("Готово");
  try {
    flushSync();
    expect(toastIn("Готово")).toBe(dialog);
  } finally {
    dismiss();
  }
});

test("a_toast_goes_back_to_the_page_when_the_dialog_closes", async () => {
  render(Toasts);
  const confirm = render(Confirm, props());
  await tick();
  const dismiss = toast("Готово");
  try {
    flushSync();
    confirm.unmount();
    flushSync();
    expect(toastIn("Готово")).toBe(document.body);
  } finally {
    dismiss();
  }
});

test("dialogs_closing_out_of_order_keep_toasts_in_the_top_one", async () => {
  render(Toasts);
  const first = render(Confirm, { ...props(), title: "Первый?" });
  render(Confirm, { ...props(), title: "Второй?" });
  await tick();
  first.unmount();
  const dismiss = toast("Готово");
  try {
    flushSync();
    expect(toastIn("Готово")).toBe(screen.getByRole("dialog", { name: "Второй?" }));
  } finally {
    dismiss();
  }
});
