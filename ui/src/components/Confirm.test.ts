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
