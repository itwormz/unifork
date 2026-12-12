import { expect, test } from "vitest";
import { lang } from "../i18n";
import { diagnostics } from "./diagnostics";
import type { About } from "../server/types";

test("copies only allowlisted build and environment values", () => {
  const prior = lang.current;
  lang.set("en");
  try {
    const info = {
      version: "0.0.1",
      commit: "a1b2c3d",
      date: "2026-12-10",
      target: "aarch64-unknown-linux-musl",
      install_method: "docker",
      router_version: "9.4.19",
      database_size_bytes: 4096,
      uptime_seconds: 120,
      site: "private-site",
      address: "192.0.2.10",
      device: "private-device",
      hostname: "private-host.example.test",
      token: "secret-token",
      key: "secret-key",
    } satisfies About & Record<string, unknown>;
    expect(diagnostics(info)).toBe([
      "UniFork version: 0.0.1",
      "Build: a1b2c3d",
      "Installation: Docker",
      "Build target: aarch64-unknown-linux-musl",
      "Controller version: 9.4.19",
      "Database size (bytes): 4096",
    ].join("\n"));
    expect(diagnostics({ ...info, router_version: info.address, commit: info.token })).not.toMatch(/192\.0\.2\.10|secret-token/);
  } finally {
    lang.set(prior);
  }
});
