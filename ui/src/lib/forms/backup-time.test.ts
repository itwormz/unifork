import { describe, expect, it } from "vitest";
import { nextBackupLocalTime } from "./backup-time";

describe("next backup time", () => {
  it("uses the offset of tomorrow's occurrence when clocks change overnight", () => {
    const now = new Date("2026-03-28T22:00:00Z");
    expect(nextBackupLocalTime("03:00", undefined, now, "Europe/Madrid")).toBe("05:00");
  });

  it("uses the offset of the next matching UTC weekday", () => {
    const now = new Date("2026-03-23T04:00:00Z");
    expect(nextBackupLocalTime("03:00", 0, now, "Europe/Madrid")).toBe("05:00");
  });

  it("hides the equivalent in UTC and wraps across midnight in other zones", () => {
    const now = new Date("2026-12-11T00:00:00Z");
    expect(nextBackupLocalTime("03:00", undefined, now, "UTC")).toBeUndefined();
    expect(nextBackupLocalTime("03:00", undefined, now, "America/New_York")).toBe("22:00");
  });
});
