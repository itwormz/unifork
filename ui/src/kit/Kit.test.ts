import { fireEvent, render, screen, within } from "@testing-library/svelte";
import { tick } from "svelte";
import { expect, test } from "vitest";
import Kit from "./Kit.svelte";

test("kit_shows_every_group_of_elements", () => {
  render(Kit);
  const titles = screen.getAllByRole("heading").map((h) => h.textContent?.trim());
  expect(titles).toEqual(expect.arrayContaining(["Kit", "Button", "IconButton and LinkButton", "Fields", "Choice", "Show", "Layers"]));
});

test("kit_opens_its_dialog_in_the_top_layer_and_closes_it", async () => {
  render(Kit);
  await fireEvent.click(screen.getByRole("button", { name: "Open a dialog" }));
  const dialog = screen.getByRole("dialog", { name: "A dialog" });
  expect((dialog as HTMLDialogElement).open).toBe(true);
  await fireEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
  await tick();
  expect(screen.queryByRole("dialog")).toBeNull();
});

test("kit_closes_its_popover_on_escape_with_the_focus_back_on_its_button", async () => {
  render(Kit);
  // The toasts are a popover too: the menu is the other one.
  const menu = () => document.querySelector("[popover]:not([role=status])");
  const opener = screen.getByRole("button", { name: "Open a popover" });
  expect(menu()).toBeNull();
  await fireEvent.click(opener);
  expect(menu()).not.toBeNull();
  await fireEvent.keyDown(window, { key: "Escape" });
  expect(menu()).toBeNull();
  expect(document.activeElement).toBe(opener);
});

test("kit_leaves_escape_to_a_dialog_opened_over_its_popover", async () => {
  render(Kit);
  const menu = () => document.querySelector("[popover]:not([role=status])");
  await fireEvent.click(screen.getByRole("button", { name: "Open a popover" }));
  await fireEvent.click(screen.getByRole("button", { name: "Open a dialog" }));
  await fireEvent.keyDown(window, { key: "Escape" });
  expect(menu()).not.toBeNull();
});
