import { fireEvent, render, screen } from "@testing-library/svelte";
import { tick } from "svelte";
import { expect, test, vi } from "vitest";
import Confirm from "./Confirm.svelte";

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
