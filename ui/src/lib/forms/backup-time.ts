export function nextBackupLocalTime(
  time: string,
  weekday: number | undefined,
  now = new Date(),
  timeZone?: string,
): string | undefined {
  if (!/^([01]\d|2[0-3]):[0-5]\d$/.test(time)) return;

  const local = new Intl.DateTimeFormat("en-GB", {
    timeZone, hour: "2-digit", minute: "2-digit", hourCycle: "h23",
  });
  if (local.resolvedOptions().timeZone === "UTC") return;

  const [hours, minutes] = time.split(":").map(Number);
  const next = new Date(now);
  next.setUTCHours(hours, minutes, 0, 0);
  const daysUntil = weekday === undefined ? 0 : (weekday - (next.getUTCDay() + 6) % 7 + 7) % 7;
  next.setUTCDate(next.getUTCDate() + daysUntil);
  if (next < now) next.setUTCDate(next.getUTCDate() + (weekday === undefined ? 1 : 7));

  return local.format(next);
}
