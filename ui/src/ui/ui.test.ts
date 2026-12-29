import { fireEvent, render, screen } from "@testing-library/svelte";
import { createRawSnippet, flushSync, tick } from "svelte";
import { afterEach, expect, test, vi } from "vitest";
import { toast, toasts } from "../lib/shell/toast.svelte";
import Button from "./Button.svelte";
import Checkbox from "./Checkbox.svelte";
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
import Switch from "./Switch.svelte";
import IconButton from "./IconButton.svelte";
import LinkButton from "./LinkButton.svelte";
import Combobox from "./Combobox.svelte";
import Popover from "./Popover.svelte";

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
  const region = screen.getByRole("status");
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

test("popover_hangs_from_its_anchor_inside_the_window", () => {
  // A phone 390 px wide, a panel 300 × 100.
  Object.defineProperty(document.documentElement, "clientWidth", { value: 390, configurable: true });
  vi.spyOn(HTMLElement.prototype, "offsetWidth", "get").mockReturnValue(300);
  vi.spyOn(HTMLElement.prototype, "offsetHeight", "get").mockReturnValue(100);
  const anchor = document.createElement("button");
  const at = (left: number, top: number) => (anchor.getBoundingClientRect = () => new DOMRect(left, top, 30, 30));
  const children = createRawSnippet(() => ({ render: () => "<p>Список</p>" }));
  const panel = () => screen.getByText("Список").parentElement!;
  const placed = () => {
    const { left, top, bottom, width, maxHeight } = panel().style;
    return { left, top, bottom, width, maxHeight };
  };
  try {
    // A button near the right edge: right edges together would put it at 100, past the window; it stops 8 px from the edge.
    at(370, 10);
    let shown = render(Popover, { props: { anchor, align: "end", children } });
    // In the top layer, without a z-index.
    expect(panel().getAttribute("popover")).toBe("manual");
    expect(panel().dataset.shown).toBe("");
    expect(placed()).toEqual({ left: "82px", top: "44px", bottom: "auto", width: "", maxHeight: `${innerHeight - 52}px` });
    shown.unmount();

    // A field near the bottom of the window, 58 px of room under it: the list opens above, as wide as the field,
    // held by its bottom edge so that it stays at the field when typing shortens it.
    at(20, innerHeight - 100);
    shown = render(Popover, { props: { anchor, align: "fill", children } });
    const above = { left: "20px", top: "auto", bottom: "104px", width: "30px", maxHeight: `${innerHeight - 112}px` };
    expect(placed()).toEqual(above);
    // Typed down to 10 px it would fit below now, but it stays where it opened.
    vi.spyOn(HTMLElement.prototype, "offsetHeight", "get").mockReturnValue(10);
    window.dispatchEvent(new Event("resize"));
    expect(placed()).toEqual(above);
    shown.unmount();

    // Room on neither side: the larger one, and the panel scrolls within it instead of running off the window.
    vi.spyOn(HTMLElement.prototype, "offsetHeight", "get").mockReturnValue(innerHeight);
    at(20, 300);
    render(Popover, { props: { anchor, align: "fill", children } });
    expect(placed()).toEqual({ left: "20px", top: "334px", bottom: "auto", width: "30px", maxHeight: `${innerHeight - 342}px` });
  } finally {
    vi.restoreAllMocks();
    Reflect.deleteProperty(document.documentElement, "clientWidth");
  }
});

test("popover_follows_its_anchor_when_the_page_moves_it_without_a_scroll_or_a_resize", () => {
  vi.useFakeTimers();
  vi.spyOn(HTMLElement.prototype, "offsetWidth", "get").mockReturnValue(100);
  vi.spyOn(HTMLElement.prototype, "offsetHeight", "get").mockReturnValue(50);
  const anchor = document.createElement("button");
  let top = 100;
  anchor.getBoundingClientRect = () => new DOMRect(20, top, 30, 30);
  const children = createRawSnippet(() => ({ render: () => "<p>Список</p>" }));
  try {
    const shown = render(Popover, { props: { anchor, align: "fill", children } });
    const panel = screen.getByText("Список").parentElement!;
    expect(panel.style.top).toBe("134px");
    // Standing still, it is not placed again.
    panel.style.top = "";
    vi.advanceTimersToNextFrame();
    expect(panel.style.top).toBe("");
    // A message that appears above the field pushes it down: nothing scrolls and no size changes.
    top = 140;
    vi.advanceTimersToNextFrame();
    expect(panel.style.top).toBe("174px");
    shown.unmount();
  } finally {
    vi.restoreAllMocks();
    vi.useRealTimers();
  }
});

test("combobox_list_opens_in_the_top_layer", async () => {
  const options = [{ value: "a", label: "Ноутбук" }];
  render(Combobox, { value: "a", options, filter: () => true, empty: () => "" });
  await fireEvent.click(screen.getByRole("combobox"));
  // A popover lies above the drawer and outside its scroll, without a z-index.
  expect(screen.getByRole("listbox").closest<HTMLElement>("[popover]")?.dataset.shown).toBe("");
});

test("switch_is_named_by_its_label_and_can_refuse_a_change", async () => {
  const hint = document.createElement("p");
  hint.id = "why";
  document.body.append(hint);
  let refuse = true;
  const onchange = vi.fn();
  render(Switch, { checked: false, label: "Проверять обновления", describedby: "why", onchange, onclick: (e: MouseEvent) => refuse && e.preventDefault() });
  const toggle = screen.getByRole<HTMLInputElement>("switch", { name: "Проверять обновления" });
  expect(toggle.getAttribute("aria-describedby")).toBe("why");
  // The page asks the server first: a refused click leaves it as it was.
  await fireEvent.click(toggle);
  expect([toggle.checked, onchange.mock.calls.length]).toEqual([false, 0]);
  refuse = false;
  // The words are part of it: a tap on them turns it too.
  await fireEvent.click(screen.getByText("Проверять обновления"));
  expect([toggle.checked, onchange.mock.calls.length]).toEqual([true, 1]);
  hint.remove();
});

test("icon_button_is_named_by_its_label_and_can_be_disabled", async () => {
  const onclick = vi.fn();
  const { rerender } = render(IconButton, { icon: "close", label: "Убрать связь с Офис", title: "Убрать", onclick });
  const button = screen.getByRole("button", { name: "Убрать связь с Офис" });
  // The words appear on hover; the drawing stays out of the name.
  expect([button.getAttribute("title"), button.getAttribute("type"), button.querySelector("svg")?.getAttribute("aria-hidden")]).toEqual(["Убрать", "button", "true"]);
  await fireEvent.click(button);
  expect(onclick).toHaveBeenCalledTimes(1);
  await rerender({ disabled: true });
  expect((button as HTMLButtonElement).disabled).toBe(true);
});

test("icon_button_shows_its_label_on_hover_unless_told_otherwise", () => {
  render(IconButton, { icon: "menu", label: "Меню", size: "sm" });
  const button = screen.getByRole("button", { name: "Меню" });
  expect([button.getAttribute("title"), button.querySelector("svg")?.getAttribute("width")]).toEqual(["Меню", "16"]);
});

test("icon_button_in_a_row_keeps_a_fine_icon_in_a_full_size_target", () => {
  render(IconButton, { icon: "close", label: "Убрать", iconSize: 16 });
  const button = screen.getByRole("button", { name: "Убрать" });
  expect([button.className.includes("md"), button.querySelector("svg")?.getAttribute("width")]).toEqual([true, "16"]);
});

test("link_button_reads_as_text_and_says_when_it_shows_more", async () => {
  const onclick = vi.fn();
  render(LinkButton, { children: text("Открыть Офис"), expanded: false, onclick });
  const link = screen.getByRole("button", { name: "Открыть Офис" });
  expect([link.getAttribute("type"), link.getAttribute("aria-expanded"), link.className.includes("link")]).toEqual(["button", "false", true]);
  await fireEvent.click(link);
  expect(onclick).toHaveBeenCalledOnce();
});

test("link_button_cut_short_keeps_its_full_name_on_hover", () => {
  render(LinkButton, { children: text("Очень длинное имя группы"), title: "Очень длинное имя группы", truncate: true, tone: "inherit" });
  const link = screen.getByRole("button", { name: "Очень длинное имя группы" });
  expect([link.getAttribute("title"), link.getAttribute("aria-expanded"), link.className.includes("truncate"), link.className.includes("inherit")]).toEqual(["Очень длинное имя группы", null, true, true]);
});

test("button_pressed_says_so", () => {
  render(Button, { children: text("Часто"), pressed: true });
  expect(screen.getByRole("button", { name: "Часто" }).getAttribute("aria-pressed")).toBe("true");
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

test("checkbox_without_words_keeps_its_name_and_room_to_tap", () => {
  const { container } = render(Checkbox, { checked: false, label: "LAN · 192.0.2.0/24", hideLabel: true });
  const box = screen.getByRole("checkbox", { name: "LAN · 192.0.2.0/24" });
  expect([container.textContent?.trim(), box.closest("label")?.classList.contains("bare")]).toEqual(["", true]);
});

test("checkbox_shows_richer_content_and_is_named_by_it", async () => {
  const onchange = vi.fn();
  render(Checkbox, { checked: false, children: text("Pixel 198.51.100.5"), onchange });
  await fireEvent.click(screen.getByText("Pixel 198.51.100.5"));
  expect([screen.getByRole("checkbox", { name: "Pixel 198.51.100.5" }).getAttribute("aria-label"), onchange.mock.calls.length]).toEqual([null, 1]);
});

test("input_takes_a_name_a_time_and_bounds_for_a_number", () => {
  render(Input, { value: "7", type: "number", label: "Сколько хранить", min: 1, max: 365 });
  const keep = screen.getByRole("spinbutton", { name: "Сколько хранить" });
  expect([keep.getAttribute("min"), keep.getAttribute("max")]).toEqual(["1", "365"]);
  render(Input, { value: "03:00", type: "time", label: "Время (UTC)" });
  expect((screen.getByLabelText("Время (UTC)") as HTMLInputElement).type).toBe("time");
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

test("tabs_leave_other_keys_alone_even_when_their_panel_is_gone", async () => {
  // On a phone Escape closes the panel at once; the tabs must not read the state that went with it.
  let gone = false;
  render(Tabs, { tabs: [{ id: "a", label: "A" }, { id: "b", label: "B" }], get active() { if (gone) throw new Error("closed"); return "a"; }, label: "T", onchange: vi.fn() });
  const tab = screen.getByRole("tab", { name: "A" });
  gone = true;
  // jsdom reports a throwing listener to window, not to the caller.
  const errors: unknown[] = [];
  const caught = (e: ErrorEvent) => { errors.push(e.error); e.preventDefault(); };
  window.addEventListener("error", caught);
  const escape = new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true });
  tab.dispatchEvent(escape);
  window.removeEventListener("error", caught);
  expect([errors, escape.defaultPrevented]).toEqual([[], false]);
});

test("empty_segmented_and_tabs_ignore_arrows", async () => {
  render(Segmented, { options: [], label: "S", value: "" });
  render(Tabs, { tabs: [], active: "", label: "T", onchange: vi.fn() });
  await fireEvent.keyDown(screen.getByRole("radiogroup"), { key: "ArrowRight" });
  await fireEvent.keyDown(screen.getByRole("tablist"), { key: "ArrowRight" });
});
