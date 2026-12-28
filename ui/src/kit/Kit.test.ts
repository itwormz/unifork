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
