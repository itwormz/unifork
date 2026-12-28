import { fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import { afterEach, expect, test, vi } from "vitest";
import { lang } from "../lib/i18n";
import type { BackupInfo, BackupSettings } from "../lib/server/types";
import SettingsData from "./SettingsData.svelte";

const settings: BackupSettings = {
  enabled: true, schedule: "daily", weekday: 0, minute: 180,
  before_apply: true, before_restore: false, before_update: true, keep: 7,
};

const manual: BackupInfo = {
  id: "sample", reason: "manual", kind: "manual", created_at: 1700000000,
  size: 4096, app_version: "0.0.1", schema_version: 3,
};

function setup(entries: BackupInfo[] = [], available = true) {
  lang.set("en");
  const fetch = vi.fn(async (url: string, init?: RequestInit) => {
    if (url.endsWith("/settings/backups")) {
      return Response.json(init?.method === "PUT" ? JSON.parse(String(init.body)) : available ? settings : null);
    }
    if (init?.method === "DELETE") entries = [];
    if (url.endsWith("/backups") && init?.method === "POST") entries = [manual];
    if (init?.method === "GET") return Response.json({ available, directory: "/state/backups", backups: entries });
    return new Response(null, { status: 204 });
  });
  vi.stubGlobal("fetch", fetch);
  const onrestore = vi.fn();
  const view = render(SettingsData, { onrestore });
  return { ...view, fetch, onrestore };
}

afterEach(() => {
  vi.unstubAllGlobals();
  lang.set("ru");
});

test("shows storage status, creates a backup and exposes its download and delete actions", async () => {
  const { fetch } = setup();
  expect(await screen.findByText("No backups yet.")).toBeTruthy();
  await fireEvent.click(screen.getByRole("button", { name: "Create backup" }));
  const download = await screen.findByRole("link", { name: "Download" });
  expect(download.getAttribute("href")).toBe("/api/v2/backups/sample");
  expect(screen.getByRole("status").textContent).toContain("/state/backups");
  await fireEvent.click(screen.getByRole("button", { name: "Delete" }));
  await fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Delete" }));
  expect(await screen.findByText("No backups yet.")).toBeTruthy();
  expect(fetch.mock.calls.some(([url, init]) => url.endsWith("/sample") && init?.method === "DELETE")).toBe(true);
});

test("requires confirmation for an existing backup and an uploaded file", async () => {
  const { container, fetch, onrestore } = setup([manual]);
  await fireEvent.click(await screen.findByRole("button", { name: "Restore" }));
  let dialog = within(screen.getByRole("dialog", { name: "Restore backup?" }));
  expect(dialog.getByText("This replaces only UniFork’s data. The router is not touched.")).toBeTruthy();
  await fireEvent.click(dialog.getByRole("button", { name: "Cancel" }));
  expect(fetch.mock.calls.some(([url]) => url.endsWith("/restore"))).toBe(false);

  await fireEvent.click(screen.getByRole("button", { name: "Restore" }));
  await fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Restore" }));
  await waitFor(() => expect(onrestore).toHaveBeenCalledTimes(1));
  expect(fetch).toHaveBeenCalledWith("/api/v2/backups/sample/restore", expect.objectContaining({ method: "POST" }));
  const fromFile = screen.getByRole("button", { name: "Restore from file…" });
  await waitFor(() => expect((fromFile as HTMLButtonElement).disabled).toBe(false));

  const file = new File(["SQLite backup"], "backup.sqlite");
  const input = container.querySelector<HTMLInputElement>('input[type="file"]')!;
  await fireEvent.change(input, { target: { files: [file] } });
  dialog = within(screen.getByRole("dialog"));
  expect(dialog.getByText("This replaces only UniFork’s data. The router is not touched.")).toBeTruthy();
  await fireEvent.click(dialog.getByRole("button", { name: "Restore" }));
  await waitFor(() => expect(onrestore).toHaveBeenCalledTimes(2));
  expect(fetch).toHaveBeenCalledWith("/api/v2/backups/upload/restore", expect.objectContaining({ body: file }));
});

test("edits schedule and event settings in UTC", async () => {
  const { fetch } = setup();
  await fireEvent.click(await screen.findByRole("radio", { name: "Every week" }));
  await fireEvent.change(screen.getByRole("combobox", { name: "Day of week" }), { target: { value: "4" } });
  await fireEvent.input(screen.getByLabelText("Time (UTC)"), { target: { value: "05:15" } });
  await fireEvent.click(screen.getByRole("checkbox", { name: "Before restoring a backup" }));
  await fireEvent.click(screen.getByRole("button", { name: "Save" }));
  const put = fetch.mock.calls.find(([, init]) => init?.method === "PUT");
  expect(JSON.parse(String(put?.[1]?.body))).toEqual({
    ...settings, schedule: "weekly", weekday: 4, minute: 315, before_restore: true,
  });
});

test("keeps automatic backups only between 1 and 365 and saves nothing else", async () => {
  const { fetch } = setup();
  const keep = await screen.findByRole("spinbutton", { name: /Keep the last/ });
  const puts = () => fetch.mock.calls.filter(([, init]) => init?.method === "PUT").length;
  // The same number written another way is no change to save.
  await fireEvent.input(keep, { target: { value: "07" } });
  await fireEvent.click(screen.getByRole("button", { name: "Save" }));
  expect([puts(), screen.queryByText(/keep between 1 and 365/)]).toEqual([0, null]);
  for (const value of ["", "0", "366", "1.5"]) {
    await fireEvent.input(keep, { target: { value } });
    await fireEvent.click(screen.getByRole("button", { name: "Save" }));
    expect(screen.getByText(/keep between 1 and 365/)).toBeTruthy();
  }
  expect(puts()).toBe(0);
});

test("explains memory mode and hides backup actions", async () => {
  setup([], false);
  expect(await screen.findByText("Backups require persistent storage.")).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Create backup" })).toBeNull();
});
