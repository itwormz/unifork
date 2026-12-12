import { fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import { afterEach, expect, test, vi } from "vitest";
import { lang } from "../lib/i18n";
import type { SettingsImportPreview } from "../lib/server/types";
import SettingsTransfer from "./SettingsTransfer.svelte";

const preview: SettingsImportPreview = {
  token: "preview-token",
  replaces_drafts: true,
  changes: [
    { action: "added", kind: "group", name: "Office" },
    { action: "changed", kind: "refresh", name: "" },
    { action: "removed", kind: "destination", name: "Old sites" },
  ],
  unresolved: [{ code: "network", name: "Office", reference: "lan-old" }],
  warnings: [{ code: "empty_group", name: "Other" }],
};

function setup() {
  lang.set("en");
  const fetch = vi.fn(async (_url: string, _init?: RequestInit) => Response.json(preview));
  vi.stubGlobal("fetch", fetch);
  const onimport = vi.fn();
  const view = render(SettingsTransfer, { pendingCount: 2, onimport });
  const input = view.container.querySelector<HTMLInputElement>('input[type="file"]')!;
  return { file: new File(["{}"], "settings.json"), input, fetch, onimport };
}

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  lang.set("ru");
});

test("shows the replacement warning, change counts and references before confirmation", async () => {
  const { file, input, fetch, onimport } = setup();
  expect(screen.getByText("You have drafts. The export contains only applied settings.")).toBeTruthy();
  await fireEvent.change(input, { target: { files: [file] } });
  const dialog = within(await screen.findByRole("dialog", { name: "Import preview" }));
  for (const text of [
    "Import will replace your existing drafts.",
    "Added (1)", "Changed (1)", "Removed (1)",
    "Group · Office", "DNS and address refresh", "Destination · Old sites",
    "Office · network lan-old could not be matched",
    "Other · group skipped because none of its members matched",
  ]) {
    expect(dialog.getByText(text)).toBeTruthy();
  }
  expect(fetch).toHaveBeenCalledTimes(1);
  expect(fetch).toHaveBeenCalledWith("/api/v2/settings/import/preview", expect.objectContaining({ body: file }));

  await fireEvent.click(dialog.getByRole("button", { name: "Replace drafts" }));
  expect(await screen.findByRole("status")).toHaveProperty("textContent", "Drafts are ready. Open the map and use Apply to review the plan.");
  expect(onimport).toHaveBeenCalledTimes(1);
  expect(fetch).toHaveBeenLastCalledWith("/api/v2/settings/import/confirm", expect.objectContaining({
    body: file,
    headers: expect.objectContaining({
      "x-unifork-import-token": preview.token,
      "x-unifork-replace-drafts": "true",
    }),
  }));
});

test("cancelling the preview does not confirm the import", async () => {
  const { file, input, fetch, onimport } = setup();
  await fireEvent.change(input, { target: { files: [file] } });
  const dialog = within(await screen.findByRole("dialog", { name: "Import preview" }));
  await fireEvent.click(dialog.getByRole("button", { name: "Cancel" }));
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(fetch).toHaveBeenCalledTimes(1);
  expect(onimport).not.toHaveBeenCalled();
});

test("downloads the applied settings with a dated JSON filename", async () => {
  const { fetch } = setup();
  const create = vi.fn(() => "blob:settings");
  const revoke = vi.fn();
  vi.stubGlobal("URL", Object.assign(class extends URL {}, { createObjectURL: create, revokeObjectURL: revoke }));
  let filename = "";
  vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(function (this: HTMLAnchorElement) {
    filename = this.download;
  });
  await fireEvent.click(screen.getByRole("button", { name: "Export to file" }));
  expect(fetch).toHaveBeenCalledWith("/api/v2/settings/export", expect.objectContaining({ method: "GET" }));
  await waitFor(() => expect(create).toHaveBeenCalledTimes(1));
  expect(filename).toMatch(/^unifork-settings-\d{4}-\d{2}-\d{2}\.json$/);
  expect(revoke).toHaveBeenCalledWith("blob:settings");
});
