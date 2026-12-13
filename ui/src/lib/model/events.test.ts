import { expect, test } from "vitest";
import { model } from "../../../tests/fixtures/model";
import { lang } from "../i18n";
import type { EventView } from "../server/types";
import { eventText } from "./events";

const event = (kind: string, params: Record<string, string>, object = "router", text = "server text"): EventView => ({
  id: 1,
  at: 0,
  level: "info",
  kind,
  object,
  params,
  text,
});

test("event_is_worded_by_kind_and_variant", () => {
  const m = model();
  expect(eventText(event("vpn_created", { name: "Офис" }), m)).toBe("VPN «Офис» создан");
  expect(eventText(event("exit_toggle_failed", { name: "wg", variant: "disable" }), m)).toBe("Не удалось выключить выход «wg»");
  expect(eventText(event("exit_switched", { name: "Сайт", from: "A", to: "B" }), m)).toBe("«Сайт»: выход «A» → «B»");
  lang.set("en");
  expect(eventText(event("vpn_created", { name: "Офис" }), m)).toBe('VPN "Офис" created');
});

test("event_reason_is_translated_by_its_codes", () => {
  const codes = JSON.stringify([{ code: "held_sharp_change", params: { before: "100", after: "1" } }]);
  const held = event("sync", { variant: "held", reason: "sharp change: 100 before, 1 now", codes });
  expect(eventText(held, model())).toBe("Новые адреса ждут подтверждения: резкое изменение: было 100, стало 1");
  const ip = event("exit_ip_check_failed", { name: "wg", reason: "not_vpn" });
  expect(eventText(ip, model())).toBe("«wg»: внешний IP не проверен — Проверить можно только VPN-выход");
});

test("event_without_a_name_takes_its_object_title", () => {
  const m = model();
  const exit = m.exits[0];
  expect(eventText(event("exit_enabled", {}, `exit:${exit.id}`), m)).toContain(exit.label ?? exit.name);
});

test("an_applied_settings_change_is_named_by_its_title", () => {
  const applied = event("apply", { variant: "applied" }, "settings:portable", "Applied: DNS, address refresh and exit labels");
  expect(eventText(applied, model())).toBe("Применено: «DNS, обновление адресов и подписи выходов»");
});

test("unknown_or_old_event_keeps_the_server_text", () => {
  expect(eventText(event("something_new", { name: "x" }), model())).toBe("server text");
  // Written before apply events had a variant.
  expect(eventText(event("apply", { name: "x" }), model())).toBe("server text");
  // A variant whose wording needs a param the event lacks.
  expect(eventText(event("router_lost", {}), model())).toBe("server text");
});

test("overlap_event_names_the_likely_winner", () => {
  const forecast = event("overlap", { name: "Видео", other: "Офис", winner: "Офис", variant: "forecast", why: "device_over_network" });
  expect(eventText(forecast, model())).toBe("«Видео» пересекается с «Офис»: вероятно, сработает «Офис»");
  const unknown = event("overlap", { name: "Видео", other: "Офис", variant: "unknown" });
  expect(eventText(unknown, model())).toBe("«Видео» пересекается с «Офис»: какое правило сработает, решает роутер");
});

test("router_changes_are_worded_with_their_fields", () => {
  const m = model();
  expect(eventText(event("rule_changed", { name: "Офис", variant: "router", fields: "exit,kill_switch" }), m)).toBe(
    "Правило «Офис» изменено на роутере — UniFork принял изменения: выход, Kill Switch",
  );
  expect(eventText(event("rule_gone", { name: "Офис" }), m)).toBe("Правило «Офис» удалено на роутере — «Куда» выключено в UniFork");
  expect(eventText(event("hand_edit", { name: "Видео" }), m)).toBe(
    "«Видео»: адреса изменены на роутере вручную — обновление приостановлено до решения",
  );
});
