import { cleanup, fireEvent, render, screen } from "@testing-library/svelte";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { model } from "../tests/fixtures/model";
import App from "./App.svelte";
import { t } from "./lib/i18n";
import { toasts } from "./lib/shell/toast.svelte";

const konami = ["ArrowUp", "ArrowUp", "ArrowDown", "ArrowDown", "ArrowLeft", "ArrowRight", "ArrowLeft", "ArrowRight", "B", "A"];

beforeEach(() => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "setInterval", "clearInterval", "performance", "requestAnimationFrame", "cancelAnimationFrame"] });
  history.replaceState(null, "", "#/map");
});

afterEach(() => {
  cleanup();
  toasts.splice(0);
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

async function mount(reduced = false) {
  vi.stubGlobal("matchMedia", (query: string) => ({
    matches: reduced && query === "(prefers-reduced-motion: reduce)",
    addEventListener() {},
    removeEventListener() {},
  }));
  const fetch = vi.fn(async () => Response.json(model()));
  vi.stubGlobal("fetch", fetch);
  const view = render(App);
  await vi.advanceTimersByTimeAsync(0);
  fetch.mockClear();
  return { ...view, fetch, logo: screen.getByRole("img", { name: "UniFork" }) };
}

async function enterCode(target: Window | HTMLElement = window) {
  for (const key of konami) await fireEvent.keyDown(target, { key });
}

async function clickLogo(logo: HTMLElement, count: number) {
  for (let i = 0; i < count; i++) await fireEvent.click(logo);
}

const off = () => screen.queryByRole("button", { name: t("spaghetti.off") });

test("the unchanged logo activates after seven clicks in succession and the toast lasts five seconds", async () => {
  // Reduced motion: the noodles stand still, so the five seconds of the toast
  // run its timer and not three hundred wobble frames.
  const { logo, fetch } = await mount(true);
  for (const attribute of ["role", "tabindex", "title", "aria-label"]) expect(logo.hasAttribute(attribute)).toBe(false);
  expect(getComputedStyle(logo).cursor).not.toBe("pointer");
  expect(logo.hasAttribute("data-spaghetti")).toBe(false);

  await clickLogo(logo, 6);
  expect(off()).toBeNull();
  await vi.advanceTimersByTimeAsync(1500);
  await clickLogo(logo, 6);
  expect(off()).toBeNull();
  await clickLogo(logo, 1);
  expect(off()).toBeTruthy();
  expect(screen.getByText(t("spaghetti.start"))).toBeTruthy();
  await vi.advanceTimersByTimeAsync(4999);
  expect(screen.getByText(t("spaghetti.start"))).toBeTruthy();
  await vi.advanceTimersByTimeAsync(1);
  expect(screen.queryByText(t("spaghetti.start"))).toBeNull();
  expect(fetch).not.toHaveBeenCalled();
});

test("Konami ignores editing fields; Escape, the chip button and navigation exit", async () => {
  const { container, fetch } = await mount();
  for (const tag of ["input", "textarea", "div"]) {
    const field = document.createElement(tag);
    if (tag === "div") field.setAttribute("contenteditable", "true");
    container.append(field);
    field.focus();
    await enterCode(field);
    expect(off()).toBeNull();
    field.remove();
  }
  await enterCode();
  expect(off()).toBeTruthy();
  await fireEvent.keyDown(window, { key: "Escape" });
  expect(off()).toBeNull();
  await enterCode();
  off()!.focus();
  expect(document.activeElement).toBe(off());
  await fireEvent.click(off()!);
  expect(off()).toBeNull();
  await enterCode();
  expect(fetch).not.toHaveBeenCalled();
  history.pushState(null, "", "#/journal");
  await fireEvent(window, new HashChangeEvent("hashchange"));
  expect(off()).toBeNull();
  history.pushState(null, "", "#/map");
  await fireEvent(window, new HashChangeEvent("hashchange"));
  expect(off()).toBeNull();
});

test("a click twirls one noodle for 800 ms and leaves the drawer and selection alone", async () => {
  const { container, fetch } = await mount();
  const face = container.querySelector<HTMLButtonElement>('[data-key="destination:1"] .face')!;
  await fireEvent.click(face);
  const drawer = screen.getByRole("complementary");
  const total = container.querySelectorAll(".line").length;
  fetch.mockClear();

  await enterCode();
  expect(screen.getByText(t("spaghetti.count", { eaten: 0, total }), { exact: false })).toBeTruthy();
  expect(container.querySelector(".wobbling")).toBeTruthy();
  const hit = container.querySelector(".noodle-hit")!;
  await fireEvent.pointerDown(hit, { button: 0, isPrimary: true, pointerId: 1 });
  await fireEvent.pointerUp(hit, { button: 0, isPrimary: true, pointerId: 1 });
  await fireEvent.click(hit);
  expect(container.querySelector(".twirling")).toBeTruthy();
  expect(container.querySelector(".pending")).toBeNull();
  expect(screen.getByRole("complementary")).toBe(drawer);
  expect(face.getAttribute("aria-pressed")).toBe("true");
  await vi.advanceTimersByTimeAsync(799);
  expect(screen.queryByText(t("spaghetti.yum"))).toBeNull();
  await vi.advanceTimersByTimeAsync(1);
  expect(screen.getByText(t("spaghetti.yum"))).toBeTruthy();
  expect(screen.getByText(t("spaghetti.count", { eaten: 1, total }), { exact: false })).toBeTruthy();
  await fireEvent.keyDown(window, { key: "Escape" });
  expect(off()).toBeNull();
  expect(screen.getByRole("complementary")).toBe(drawer);
  expect(face.getAttribute("aria-pressed")).toBe("true");
  expect(fetch).not.toHaveBeenCalled();
});

test("reduced motion eats immediately and finishing the plate restores every route", async () => {
  const { container, fetch } = await mount(true);
  const original = [...container.querySelectorAll(".line")].map((line) => line.getAttribute("d"));
  const total = original.length;
  expect(total).toBeGreaterThan(0);

  await enterCode();
  expect(container.querySelector(".wobbling, .twirling, .popping")).toBeNull();
  for (let eaten = 1; eaten <= total; eaten++) {
    await fireEvent.click(container.querySelector(".noodle-hit")!);
    expect(screen.getByText(t("spaghetti.count", { eaten, total }), { exact: false })).toBeTruthy();
    expect(container.querySelector(".wobbling, .twirling, .popping")).toBeNull();
    expect(screen.queryByRole("complementary")).toBeNull();
  }
  await vi.advanceTimersByTimeAsync(900);
  expect(off()).toBeNull();
  expect(screen.getByText(t("spaghetti.done"))).toBeTruthy();
  expect(screen.queryByText(t("spaghetti.start"))).toBeNull();
  expect([...container.querySelectorAll(".line")].map((line) => line.getAttribute("d"))).toEqual(original);
  expect(fetch).not.toHaveBeenCalled();
});
