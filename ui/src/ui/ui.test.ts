import { fireEvent, render, screen } from "@testing-library/svelte";
import { createRawSnippet, flushSync, tick } from "svelte";
import { afterEach, expect, test, vi } from "vitest";
import { toast, toasts } from "../lib/shell/toast.svelte";
import Button from "./Button.svelte";
import Checkbox from "./Checkbox.svelte";
import Chips from "./Chips.svelte";
import Field from "./Field.svelte";
import Icon from "./Icon.svelte";
import Input from "./Input.svelte";
import OrderedList from "./OrderedList.svelte";
import Segmented from "./Segmented.svelte";
import Select from "./Select.svelte";
import KeyValue from "./KeyValue.svelte";
import Section from "./Section.svelte";
import Tabs from "./Tabs.svelte";
import Textarea from "./Textarea.svelte";
import Toasts from "./Toasts.svelte";

const text = (s: string) => createRawSnippet(() => ({ render: () => `<span>${s}</span>` }));

afterEach(() => {
  vi.useRealTimers();
  toasts.length = 0;
});

test("button_busy_keeps_width_and_sets_aria_busy", async () => {
  const { rerender } = render(Button, { children: text("Проверить"), busy: false });
  const button = screen.getByRole("button");
  expect(button.getAttribute("aria-busy")).toBe("false");
  await rerender({ children: text("Проверить"), busy: true });
  // The label stays in the layout (only hidden), so the width is the same.
  expect(button.getAttribute("aria-busy")).toBe("true");
  expect(button.querySelector(".label")?.classList.contains("hidden")).toBe(true);
  expect(button.textContent).toContain("Проверить");
  expect(button.querySelector(".spin")).not.toBeNull();
});

test("field_links_label_and_shows_error_alert", () => {
  const input = createRawSnippet((id: () => string) => ({ render: () => `<input id="${id()}" />` }));
  render(Field, { label: "Имя", error: "Нельзя пустое", children: input });
  const field = screen.getByLabelText("Имя");
  expect(field.tagName).toBe("INPUT");
  expect(screen.getByRole("alert").textContent).toBe("Нельзя пустое");
});

test("input_binds_value", async () => {
  let value = "a";
  render(Input, { get value() { return value; }, set value(v) { value = v; } });
  const input = screen.getByRole<HTMLInputElement>("textbox");
  expect(input.value).toBe("a");
  await fireEvent.input(input, { target: { value: "abc" } });
  expect(value).toBe("abc");
});

test("select_renders_options_and_binds", async () => {
  let value = "a";
  const options = [
    { value: "a", label: "Первый" },
    { value: "b", label: "Второй" },
    { value: "c", label: "Третий", disabled: true },
  ];
  render(Select, { options, get value() { return value; }, set value(v) { value = v; } });
  expect(screen.getAllByRole("option")).toHaveLength(3);
  expect(screen.getByRole<HTMLOptionElement>("option", { name: "Третий" }).disabled).toBe(true);
  await fireEvent.change(screen.getByRole("combobox"), { target: { value: "b" } });
  expect(value).toBe("b");
});

test("checkbox_toggles_with_label_click", async () => {
  let checked = false;
  render(Checkbox, { label: "Включено", get checked() { return checked; }, set checked(v) { checked = v; } });
  await fireEvent.click(screen.getByText("Включено"));
  expect(checked).toBe(true);
  expect(screen.getByRole<HTMLInputElement>("checkbox").checked).toBe(true);
});

test("segmented_arrows_move_selection", async () => {
  let value = "a";
  const options = [
    { value: "a", label: "Адреса" },
    { value: "b", label: "Домены" },
  ];
  render(Segmented, { options, label: "Тип", get value() { return value; }, set value(v) { value = v; } });
  expect(screen.getByRole("radiogroup", { name: "Тип" })).toBeTruthy();
  expect(screen.getByRole("radio", { name: "Адреса" }).getAttribute("aria-checked")).toBe("true");
  await fireEvent.keyDown(screen.getByRole("radio", { name: "Адреса" }), { key: "ArrowRight" });
  expect(value).toBe("b");
  expect(document.activeElement).toBe(screen.getByRole("radio", { name: "Домены" }));
  await fireEvent.keyDown(document.activeElement!, { key: "ArrowLeft" });
  expect(value).toBe("a");
});

test("chips_add_and_remove", async () => {
  const onadd = vi.fn();
  const onremove = vi.fn();
  render(Chips, {
    items: [{ value: "1", label: "Офис" }],
    available: [{ value: "2", label: "Гости" }],
    label: "Кто",
    addLabel: "Добавить",
    onadd,
    onremove,
  });
  await fireEvent.click(screen.getByRole("button", { name: "Убрать: Офис" }));
  expect(onremove).toHaveBeenCalledWith("1");
  await fireEvent.change(screen.getByRole("combobox", { name: "Добавить" }), { target: { value: "2" } });
  expect(onadd).toHaveBeenCalledWith("2");
});

test("ordered_list_up_down_buttons_call_onmove", async () => {
  const onmove = vi.fn();
  const onremove = vi.fn();
  render(OrderedList, {
    items: [
      { key: "a", label: "wg-nl", status: "ok" },
      { key: "b", label: "WAN" },
    ],
    label: "Через что",
    onmove,
    onremove,
  });
  expect(screen.getByRole<HTMLButtonElement>("button", { name: "Выше: wg-nl" }).disabled).toBe(true);
  await fireEvent.click(screen.getByRole("button", { name: "Ниже: wg-nl" }));
  expect(onmove).toHaveBeenCalledWith(0, 1);
  await fireEvent.click(screen.getByRole("button", { name: "Выше: WAN" }));
  expect(onmove).toHaveBeenCalledWith(1, 0);
  await fireEvent.click(screen.getByRole("button", { name: "Убрать: WAN" }));
  expect(onremove).toHaveBeenCalledWith("b");
});

test("tabs_arrows_and_home_end", async () => {
  const onchange = vi.fn();
  const tabs = [
    { id: "overview", label: "Обзор" },
    { id: "settings", label: "Настройки" },
    { id: "journal", label: "Журнал" },
  ];
  render(Tabs, { tabs, active: "settings", label: "Раздел", onchange });
  const list = screen.getByRole("tab", { name: "Настройки" });
  await fireEvent.keyDown(list, { key: "ArrowRight" });
  expect(onchange).toHaveBeenLastCalledWith("journal");
  await fireEvent.keyDown(list, { key: "ArrowLeft" });
  expect(onchange).toHaveBeenLastCalledWith("overview");
  await fireEvent.keyDown(list, { key: "Home" });
  expect(onchange).toHaveBeenLastCalledWith("overview");
  await fireEvent.keyDown(list, { key: "End" });
  expect(onchange).toHaveBeenLastCalledWith("journal");
});

test("toast_disappears_after_3s", async () => {
  vi.useFakeTimers();
  render(Toasts);
  toast("Сохранено");
  flushSync();
  expect(screen.getByText("Сохранено")).toBeTruthy();
  vi.advanceTimersByTime(2999);
  flushSync();
  expect(screen.queryByText("Сохранено")).not.toBeNull();
  vi.advanceTimersByTime(1);
  flushSync();
  expect(screen.queryByText("Сохранено")).toBeNull();
  await tick();
});

test("toasts_open_in_the_top_layer", () => {
  render(Toasts);
  // jsdom does not know that an open popover is visible.
  const region = screen.getByRole("status", { hidden: true });
  // A popover sits in the top layer, above the drawer, without a z-index. It opens before any message,
  // so screen readers know the live region when the first one arrives.
  expect(region.getAttribute("popover")).toBe("manual");
  expect(region.dataset.shown).toBe("");
  const dismiss = toast("Сохранено");
  try {
    flushSync();
    expect(region.textContent).toBe("Сохранено");
  } finally {
    dismiss();
  }
});

test("icon_has_no_title_and_is_aria_hidden", () => {
  const { container } = render(Icon, { name: "map" });
  const svg = container.querySelector("svg")!;
  expect(svg.getAttribute("aria-hidden")).toBe("true");
  expect(svg.querySelector("title")).toBeNull();
  expect(svg.getAttribute("width")).toBe("20");
});

test("ordered_list_drag_sets_data_and_drops", async () => {
  const onmove = vi.fn();
  render(OrderedList, { items: [{ key: "a", label: "A" }, { key: "b", label: "B" }], label: "L", onmove, onremove: vi.fn() });
  const rows = screen.getAllByRole("listitem");
  const setData = vi.fn();
  await fireEvent.dragStart(rows[0], { dataTransfer: { setData } });
  expect(setData).toHaveBeenCalledWith("text/plain", "a");
  await fireEvent.drop(rows[1]);
  expect(onmove).toHaveBeenCalledWith(0, 1);
});

test("ordered_list_focus_follows_moved_row", async () => {
  let items = [{ key: "a", label: "A" }, { key: "b", label: "B" }, { key: "c", label: "C" }];
  let redraw: (p: { items: typeof items }) => unknown = () => {};
  const onmove = (from: number, to: number) => {
    const [m] = items.splice(from, 1);
    items.splice(to, 0, m);
    void redraw({ items: [...items] });
  };
  const { rerender } = render(OrderedList, { items, label: "L", onmove, onremove: vi.fn() });
  redraw = rerender;
  const down = screen.getByRole("button", { name: "Ниже: A" });
  down.focus();
  await fireEvent.click(down);
  await tick();
  expect(document.activeElement).toBe(screen.getByRole("button", { name: "Ниже: A" }));
});

test("button_busy_ignores_clicks_and_keeps_focus", async () => {
  const onclick = vi.fn();
  render(Button, { children: text("Ок"), busy: true, onclick });
  const b = screen.getByRole<HTMLButtonElement>("button");
  expect(b.disabled).toBe(false);
  expect(b.getAttribute("aria-disabled")).toBe("true");
  await fireEvent.click(b);
  expect(onclick).not.toHaveBeenCalled();
});

test("button_busy_submit_does_not_submit_the_form", async () => {
  const onsubmit = vi.fn((e: Event) => e.preventDefault());
  const { container, rerender } = render(Button, { children: text("Ок"), busy: true, type: "submit" });
  const form = document.createElement("form");
  form.addEventListener("submit", onsubmit);
  form.append(container.querySelector("button")!);
  document.body.append(form);
  await fireEvent.click(form.querySelector("button")!);
  expect(onsubmit).not.toHaveBeenCalled();
  await rerender({ busy: false });
  await fireEvent.click(form.querySelector("button")!);
  expect(onsubmit).toHaveBeenCalledTimes(1);
  form.remove();
});

test("input_number_binds_string", async () => {
  let value = "1";
  render(Input, { type: "number", get value() { return value; }, set value(v) { value = v; } });
  await fireEvent.input(screen.getByRole("spinbutton"), { target: { value: "42" } });
  expect(value).toBe("42");
});

test("textarea_binds_value", async () => {
  let value = "x";
  render(Textarea, { rows: 2, get value() { return value; }, set value(v) { value = v; } });
  const area = screen.getByRole<HTMLTextAreaElement>("textbox");
  expect(area.rows).toBe(2);
  await fireEvent.input(area, { target: { value: "yy" } });
  expect(value).toBe("yy");
});

test("section_shows_title_and_content", () => {
  render(Section, { title: "Связи", children: text("внутри") });
  expect(screen.getByRole("heading", { name: "Связи" })).toBeTruthy();
  expect(screen.getByText("внутри")).toBeTruthy();
});

test("key_value_shows_label_value_and_title", () => {
  render(KeyValue, { label: "Статус", value: "ok", highlight: true });
  expect(screen.getByText("Статус")).toBeTruthy();
  const v = screen.getByText("ok");
  expect(v.getAttribute("title")).toBe("ok");
});

test("key_value_list_puts_each_item_on_its_line_and_expands", async () => {
  const items = ["a.example", "b.example", "c.example", "d.example", "e.example", "f.example", "g.example"];
  const { container } = render(KeyValue, { label: "Источник", items });
  expect([...container.querySelectorAll(".item")].map((e) => e.textContent)).toEqual(items.slice(0, 5));
  await fireEvent.click(screen.getByRole("button", { name: "ещё 2" }));
  expect([...container.querySelectorAll(".item")].map((e) => e.textContent)).toEqual(items);
  await fireEvent.click(screen.getByRole("button", { name: "Свернуть" }));
  expect(container.querySelectorAll(".item").length).toBe(5);
});

test("key_value_empty_list_shows_a_dash", () => {
  render(KeyValue, { label: "Сети", items: [] });
  expect(screen.getByText("—")).toBeTruthy();
  expect(screen.queryByRole("button")).toBeNull();
});

test("field_hint_is_keyboard_reachable", () => {
  render(Field, { label: "A", hint: "Подсказка", children: createRawSnippet(() => ({ render: () => "<i></i>" })) });
  const hint = screen.getByRole("button", { name: "Подсказка" });
  hint.focus();
  expect(document.activeElement).toBe(hint);
});

test("empty_segmented_and_tabs_ignore_arrows", async () => {
  render(Segmented, { options: [], label: "S", value: "" });
  render(Tabs, { tabs: [], active: "", label: "T", onchange: vi.fn() });
  await fireEvent.keyDown(screen.getByRole("radiogroup"), { key: "ArrowRight" });
  await fireEvent.keyDown(screen.getByRole("tablist"), { key: "ArrowRight" });
});
