import { fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import { afterEach, expect, test, vi } from "vitest";
import { lang } from "../lib/i18n";
import type { About, UpdateStatus } from "../lib/server/types";
import SettingsAbout from "./SettingsAbout.svelte";

const about: About = {
  version: "0.0.1",
  commit: "a1b2c3d",
  date: "2026-12-10",
  target: "aarch64-unknown-linux-musl",
  install_method: "docker",
  router_version: "9.4.19",
  database_size_bytes: 4096,
  uptime_seconds: 120,
  site: "private-site",
};

const initial: UpdateStatus = {
  available: false, enabled: true, automatic: false, unavailable: "docker",
  installation: { state: "idle" }, checked_at: null, failed: false, latest: null,
};
const newer: UpdateStatus = {
  ...initial,
  available: true,
  latest: { version: "0.0.2", url: "https://github.com/itwormz/unifork/releases/tag/v0.0.2", notes: "Sample notes" },
};

afterEach(() => {
  vi.unstubAllGlobals();
  lang.set("ru");
});

test("checks for updates, shows release notes and saves the opt-out", async () => {
  lang.set("en");
  const fetch = vi.fn(async (url: string, init?: RequestInit) => {
    if (url.endsWith("/check")) return Response.json(newer);
    if (url.endsWith("/updates")) {
      return Response.json(init?.method === "PUT" ? { ...newer, enabled: false, available: false } : initial);
    }
    return Response.json(about);
  });
  vi.stubGlobal("fetch", fetch);
  render(SettingsAbout);
  await fireEvent.click(await screen.findByRole("button", { name: "Check now" }));
  expect(await screen.findByText("Version 0.0.2 is available")).toBeTruthy();
  await fireEvent.click(screen.getByRole("button", { name: "What’s new" }));
  expect(screen.getByText("Sample notes")).toBeTruthy();
  expect(screen.getByRole("link", { name: "View release on GitHub ↗" })).toHaveProperty("href", newer.latest?.url);
  const toggle = screen.getByRole<HTMLInputElement>("switch", { name: "Check for updates" });
  await fireEvent.click(toggle);
  await waitFor(() => expect(toggle.checked).toBe(false));
  expect(fetch.mock.calls.some(([, init]) => init?.method === "PUT" && init.body === '{"enabled":false}')).toBe(true);
  expect(screen.getByRole<HTMLButtonElement>("button", { name: "Check now" }).disabled).toBe(true);
});

test("copies the diagnostics without including the site", async () => {
  lang.set("en");
  vi.stubGlobal("fetch", vi.fn(async () => Response.json(about)));
  const writeText = vi.fn(async () => {});
  vi.stubGlobal("navigator", { clipboard: { writeText } });
  render(SettingsAbout, { updates: initial });
  await fireEvent.click(await screen.findByRole("button", { name: "Copy diagnostics" }));
  expect(writeText).toHaveBeenCalledWith(expect.stringContaining("Build: a1b2c3d"));
  expect(writeText).not.toHaveBeenCalledWith(expect.stringContaining("private-site"));
});

test("shows the database size in kilobytes and megabytes", async () => {
  lang.set("en");
  vi.stubGlobal("fetch", vi.fn(async () => Response.json({ ...about, database_size_bytes: 286720 })));
  const { unmount } = render(SettingsAbout, { updates: initial });
  expect(await screen.findByText("280 kB")).toBeTruthy();
  unmount();
  vi.stubGlobal("fetch", vi.fn(async () => Response.json({ ...about, database_size_bytes: 5 * 1024 ** 2 })));
  render(SettingsAbout, { updates: initial });
  expect(await screen.findByText("5 MB")).toBeTruthy();
});

test("disables automatic installs in Docker and explains why", async () => {
  lang.set("en");
  vi.stubGlobal("fetch", vi.fn(async () => Response.json(about)));
  render(SettingsAbout, { updates: newer });
  const toggle = await screen.findByRole<HTMLInputElement>("switch", { name: "Install updates automatically" });
  expect(toggle.disabled).toBe(true);
  expect(toggle.checked).toBe(false);
  expect(screen.getByText("Docker: update the image instead")).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Install 0.0.2" })).toBeNull();
});

test("persists automatic mode and confirms a manual install for the offered version", async () => {
  lang.set("en");
  const offered = { ...newer, unavailable: null };
  const fetch = vi.fn(async (url: string, init?: RequestInit) => {
    if (url.endsWith("/automatic")) return Response.json({ ...offered, automatic: true });
    if (url.endsWith("/install")) return Response.json({ ...offered, installation: { state: "installing" } });
    return Response.json({ ...about, install_method: "systemd" });
  });
  vi.stubGlobal("fetch", fetch);
  render(SettingsAbout, { updates: offered });
  const toggle = await screen.findByRole<HTMLInputElement>("switch", { name: "Install updates automatically" });
  expect(toggle.checked).toBe(false);
  await fireEvent.click(toggle);
  await waitFor(() => expect(toggle.checked).toBe(true));
  expect(fetch.mock.calls.some(([url, init]) => url.endsWith("/automatic") && init?.body === '{"enabled":true}')).toBe(true);
  const install = screen.getByRole("button", { name: "Install 0.0.2" });
  await fireEvent.click(install);
  const dialog = screen.getByRole("dialog", { name: "Install version 0.0.2?" });
  expect(fetch.mock.calls.some(([url]) => url.endsWith("/install"))).toBe(false);
  await fireEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
  expect(screen.queryByRole("dialog")).toBeNull();
  await fireEvent.click(install);
  await fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Install 0.0.2" }));
  expect(await screen.findByText("Installing update…")).toBeTruthy();
  expect(fetch.mock.calls.some(([url, init]) => url.endsWith("/install") && init?.body === '{"version":"0.0.2"}')).toBe(true);
});
