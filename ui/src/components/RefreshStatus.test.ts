import { fireEvent, render, screen } from "@testing-library/svelte";
import { afterEach, expect, test, vi } from "vitest";
import { addressRefreshStatus, refreshAddressesNow } from "../lib/server/api";
import { lang } from "../lib/i18n";
import RefreshStatus from "./RefreshStatus.svelte";

afterEach(() => {
  vi.unstubAllGlobals();
  lang.set("ru");
});

test("Refresh now sends an authenticated POST and shows the returned status", async () => {
  lang.set("en");
  const summary = { last_success: null, next_due: null, errors: {} };
  const fetch = vi.fn(async (_url: string, init?: RequestInit) => Response.json(init?.method === "POST"
    ? { ...summary, last_success: 100, next_due: 160, errors: { "42": "DNS timeout" } }
    : summary));
  vi.stubGlobal("fetch", fetch);
  render(RefreshStatus, { readStatus: addressRefreshStatus, runRefresh: refreshAddressesNow });
  expect(await screen.findByText(/none scheduled/)).toBeTruthy();
  await fireEvent.click(screen.getByRole("button", { name: "Refresh now" }));
  expect(await screen.findByText("Destination #42: DNS timeout")).toBeTruthy();
  expect(fetch).toHaveBeenLastCalledWith("/api/v2/settings/refresh/status", {
    method: "POST", credentials: "same-origin",
  });
});
