import { expect, test } from "vitest";
import { item } from "../../../tests/fixtures/plan";
import type { CodeView, PlanItemView } from "../server/types";
import { lang, plural, words } from "../i18n";
import { model } from "../../../tests/fixtures/model";
import { canApply, confirmedIds, divergedText, planTitle, reasonText, summarize, summaryLines } from "./queue";

const plan: PlanItemView[] = [
  item({ id: "destination:1", action: "create", destinations: [1], addresses: 3, kill_switch: true }),
  item({ id: "destination:2", action: "update", destinations: [2], addresses: 2, kill_switch: false }),
  item({
    id: "destination:3",
    action: "delete",
    destinations: [3],
    kill_switch: true,
    blocked: "нужно подтверждение удаления",
    needs_confirmation: true,
  }),
  item({ id: "group:1", action: "local", writes_router: false }),
  item({ id: "destination:4", action: "link", writes_router: false, destinations: [4] }),
  item({ id: "destination:5", action: "create", destinations: [5], addresses: 7, kill_switch: true, blocked: "адреса ещё не получены" }),
];

test("summary_counts_router_and_local", () => {
  const s = summarize(plan);
  // An unconfirmed delete goes nowhere yet.
  expect(s.router.map((i) => i.id)).toEqual(["destination:1", "destination:2"]);
  expect(s.local.map((i) => i.id)).toEqual(["group:1", "destination:4"]);
  expect(s.blocked.map((i) => i.id)).toEqual(["destination:5"]);
  expect(s.needConfirm.map((i) => i.id)).toEqual(["destination:3"]);
  // Blocked items send nothing.
  expect(s.records).toBe(5);
  expect(s.killSwitch).toBe(1);
  expect(summaryLines(s)).toEqual([
    "В роутер: 2 правила (5 записей)",
    "С Kill Switch: 1 «Куда»",
    "Только в UniFork: 2",
    "Ждут подтверждения: 1",
    "Не применится: 1",
  ]);
});

test("summary_counts_a_confirmed_delete_as_a_router_write", () => {
  const s = summarize(plan, new Set(["destination:3"]));
  expect(s.router.map((i) => i.id)).toEqual(["destination:1", "destination:2", "destination:3"]);
  expect(s.needConfirm).toEqual([]);
  // A delete sends no entries, and a deleted rule no longer blocks anything.
  expect(s.records).toBe(5);
  expect(s.killSwitch).toBe(1);
  expect(summaryLines(s)[0]).toBe("В роутер: 3 правила (5 записей)");
});

test("summary_lines_skip_empty_parts", () => {
  expect(summaryLines(summarize([item({ id: "group:1", action: "local", writes_router: false })]))).toEqual([
    "Только в UniFork: 1",
  ]);
  expect(summaryLines(summarize([item({ id: "destination:1", addresses: 1 })]))).toEqual(["В роутер: 1 правило (1 запись)"]);
});

test("plural_picks_russian_forms", () => {
  expect([1, 2, 5, 11, 12, 21, 22, 25, 111].map((n) => plural(n, words.rule))).toEqual([
    "правило",
    "правила",
    "правил",
    "правил",
    "правил",
    "правило",
    "правила",
    "правил",
    "правил",
  ]);
});

test("apply_needs_one_runnable_item", () => {
  const del = plan[2];
  const hard = plan[5];
  expect(canApply([hard], new Set())).toBe(false);
  expect(canApply([hard, del], new Set())).toBe(false);
  expect(canApply([hard, del], new Set(["destination:3"]))).toBe(true);
  expect(canApply([plan[3]], new Set())).toBe(true);
  expect(canApply([], new Set())).toBe(false);
});

test("confirmed_ids_keep_only_confirmable_items", () => {
  expect(confirmedIds(plan, new Set(["destination:3", "destination:1", "gone"]))).toEqual(["destination:3"]);
});

test("reason_text_translates_router_errors", () => {
  expect(reasonText("router unavailable: timeout")).toBe("роутер недоступен: timeout");
  expect(reasonText("router rejected the change: bad field")).toBe("роутер отклонил изменение: bad field");
  expect(reasonText("rule was changed on the router meanwhile")).toBe("правило изменили в UniFi за это время");
  expect(reasonText("change not confirmed by read-back: name")).toBe("роутер не подтвердил изменение: name");
  expect(reasonText("unsupported by this router: x")).toBe("роутер этого не умеет: x");
  expect(reasonText("роутер изменён, но UniFork не сохранил это: disk full")).toBe(
    "роутер изменён, но UniFork не сохранил это: disk full",
  );
  expect(reasonText("unknown reason")).toBe("unknown reason");
  expect(reasonText("something new")).toBe("something new");
  expect(reasonText(null)).toBe("");
});

test("reason_text_in_english_keeps_router_words", () => {
  lang.set("en");
  expect(reasonText("router unavailable: timeout")).toBe("router unavailable: timeout");
  expect(reasonText("rule was changed on the router meanwhile")).toBe("the rule was changed in UniFi meanwhile");
  expect(summaryLines(summarize([item({ id: "destination:1", addresses: 3 })]))).toEqual(["To the router: 1 rule (3 entries)"]);
});

test("reason_codes_follow_the_language_with_the_server_text_as_fallback", () => {
  const codes: CodeView[] = [
    { code: "network_missing", params: { network: "lab" } },
    { code: "too_many_addresses", params: { count: "3", max: "2" } },
  ];
  const raw = "сеть недоступна: lab; слишком много адресов: 3 > 2";
  expect(reasonText(raw, codes)).toBe(raw);
  lang.set("en");
  expect(reasonText(raw, codes)).toBe("network unavailable: lab; too many addresses: 3 > 2");
  expect(reasonText("нужно подтверждение удаления", [{ code: "needs_confirmation", params: {} }])).toBe(
    "awaiting confirmation of the delete",
  );
  expect(reasonText("пустой набор адресов", [{ code: "held_empty", params: {} }])).toBe("the new address set is empty");
  expect(reasonText("ждёт применения своих «Куда»", [{ code: "waits_for_destinations", params: {} }])).toBe(
    "waits for its destinations to apply",
  );
  // A code this UI does not know: the server text as it came.
  expect(reasonText("что-то новое", [{ code: "brand_new", params: {} }])).toBe("что-то новое");
  // No codes: router texts are still translated.
  expect(reasonText("router unavailable: x", [])).toBe("router unavailable: x");
});

test("plan_titles_are_built_from_ids", () => {
  const m = model();
  m.groups[1].draft = "Delete";
  const title = (over: Partial<PlanItemView> & { id: string }) => planTitle(item(over), m);
  lang.set("en");
  // A rule item is titled by its destination.
  expect(title({ id: "destination:1", title: "Создать правило «Офис»" })).toBe("Destination “Офис”");
  // A rule delete keeps the rule's name.
  expect(title({ id: "destination:4", action: "delete", title: "Удалить правило «Список (2)»", rule_name: "Список (2)" })).toBe(
    "Rule “Список (2)”",
  );
  // No rule name sent: the server's title.
  expect(title({ id: "destination:4", action: "delete", title: "Удалить правило «x»" })).toBe("Удалить правило «x»");
  expect(title({ id: "group:1", action: "local", writes_router: false })).toBe("Group “Телефоны”");
  expect(title({ id: "group:2", action: "local", writes_router: false })).toBe("Delete group “Все устройства”");
  expect(title({ id: "destination:3", action: "local", writes_router: false })).toBe("Destination “Видео”");
  // Nothing in the model to name it by: the server's title.
  expect(title({ id: "destination:99", title: "Создать правило «X»" })).toBe("Создать правило «X»");
  lang.set("ru");
  expect(title({ id: "group:2", action: "local", writes_router: false })).toBe("Удалить группу «Все устройства»");
});

test("diverged_names_destinations_or_numbers_them", () => {
  lang.set("en");
  expect(divergedText([1, 42], { 1: "Офис" })).toBe("The router already carries some of the changes: Офис; #42");
  lang.set("ru");
  expect(divergedText([42], {})).toBe("Роутер уже несёт часть изменений: №42");
});
