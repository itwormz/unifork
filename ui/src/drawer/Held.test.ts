import { fireEvent, render, screen, within } from "@testing-library/svelte";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { model } from "../../tests/fixtures/model";
import { item } from "../../tests/fixtures/plan";
import App from "../App.svelte";
import { guard } from "../lib/shell/guard.svelte";
import { routingLock } from "../lib/model/savelock.svelte";

// What keeps the drawer in place: a request that runs and a Confirm that waits. Escape and ✕ do nothing then;
// a Confirm takes its own Escape first.

const WG = "[Interface]\nPrivateKey = PLACEHOLDER\n\n[Peer]\nPublicKey = PLACEHOLDER\nEndpoint = vpn.example.com:51820\nAllowedIPs = 0.0.0.0/0\n";

type Handler = (path: string, init?: RequestInit) => Response | Promise<Response> | undefined;

beforeEach(() => {
  Element.prototype.getAnimations = () => [];
  vi.useFakeTimers();
  vi.setSystemTime(1_000_000);
  history.replaceState(null, "", "#/map");
});
afterEach(() => {
  guard.dirty = false;
  routingLock.busy = false;
  routingLock.stale = false;
  vi.useRealTimers();
  vi.unstubAllGlobals();
  history.replaceState(null, "", location.pathname);
});

async function mount(handler: Handler = () => undefined) {
  vi.stubGlobal(
    "fetch",
    vi.fn(async (path: string, init?: RequestInit) => {
      const own = await handler(path, init);
      if (own) return own;
      if (path === "/api/v2/session") return new Response(JSON.stringify({ user: "admin" }));
      if (path === "/api/v2/plan") return new Response(JSON.stringify({ items: [] }));
      if (path.startsWith("/api/v2/events")) return new Response(JSON.stringify({ events: [] }));
      if (path.endsWith("/versions")) return new Response("[]");
      return new Response(JSON.stringify(model()));
    }),
  );
  const view = render(App);
  await vi.advanceTimersByTimeAsync(0);
  return view;
}
const face = (container: HTMLElement, key: string) => container.querySelector<HTMLButtonElement>(`[data-key="${key}"] > button.face`)!;
const drawer = () => screen.getByRole("complementary");
const closed = async () => {
  await vi.advanceTimersByTimeAsync(300);
  expect(screen.queryByRole("complementary")).toBeNull();
};

test("escape_closes_the_confirm_not_the_drawer", async () => {
  const { container } = await mount();
  await fireEvent.dblClick(face(container, "exit:vpn1"));
  await fireEvent.click(within(drawer()).getByRole("checkbox", { name: "Включён" }));
  expect(screen.getByRole("dialog")).toBeTruthy();
  await fireEvent.keyDown(window, { key: "Escape" });
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(drawer()).toBeTruthy();
  await fireEvent.keyDown(window, { key: "Escape" });
  await closed();
});

test("escape_is_ignored_while_a_save_runs", async () => {
  let done!: () => void;
  const { container } = await mount((path, init) =>
    init?.method === "PUT" && path.endsWith("/label")
      ? new Promise<Response>((r) => (done = () => r(new Response(null, { status: 204 }))))
      : undefined,
  );
  await fireEvent.dblClick(face(container, "exit:vpn1"));
  await fireEvent.input(within(drawer()).getByLabelText("Подпись"), { target: { value: "Новая" } });
  await fireEvent.click(within(drawer()).getByRole("button", { name: "Сохранить" }));
  await vi.advanceTimersByTimeAsync(0);
  await fireEvent.keyDown(window, { key: "Escape" });
  await vi.advanceTimersByTimeAsync(300);
  expect(drawer()).toBeTruthy();
  expect((within(drawer()).getAllByRole("button", { name: "Закрыть" })[0] as HTMLButtonElement).disabled).toBe(true);
  done();
  await vi.advanceTimersByTimeAsync(0);
  await fireEvent.keyDown(window, { key: "Escape" });
  await closed();
});

test("escape_in_the_version_confirm_keeps_the_editor", async () => {
  const { container } = await mount((path) =>
    path === "/api/v2/destinations/3/versions"
      ? new Response(
          JSON.stringify([
            { id: 2, created_at: 1, status: "Current", count: 3, added: 0, removed: 0 },
            { id: 1, created_at: 0, status: "Previous", count: 9, added: 0, removed: 0 },
          ]),
        )
      : undefined,
  );
  await fireEvent.dblClick(face(container, "destination:3"));
  const input = within(drawer()).getByLabelText("Имя") as HTMLInputElement;
  await fireEvent.input(input, { target: { value: "Видео 2" } });
  await fireEvent.click(await within(drawer()).findByRole("button", { name: "Откатить сюда" }));
  expect(screen.getByRole("dialog")).toBeTruthy();
  await fireEvent.keyDown(window, { key: "Escape" });
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(input.value).toBe("Видео 2");
  expect(drawer()).toBeTruthy();
});

test("escape_is_ignored_while_applying", async () => {
  let done!: () => void;
  await mount((path, init) => {
    if (path === "/api/v2/plan") return new Response(JSON.stringify({ items: [item({ id: "destination:1", action: "create", destinations: [1] })] }));
    if (path === "/api/v2/plan/apply" && init?.method === "POST") {
      return new Promise<Response>((r) => (done = () => r(new Response(JSON.stringify({ items: [{ id: "destination:1", result: "applied", reason: null }] })))));
    }
    return undefined;
  });
  await fireEvent.click(screen.getByRole("button", { name: "Применить · 2" }));
  await vi.advanceTimersByTimeAsync(0);
  await fireEvent.click(within(drawer()).getByRole("button", { name: "Применить" }));
  await vi.advanceTimersByTimeAsync(0);
  await fireEvent.keyDown(window, { key: "Escape" });
  await vi.advanceTimersByTimeAsync(300);
  expect(drawer()).toBeTruthy();
  done();
  await vi.advanceTimersByTimeAsync(0);
  expect(within(drawer()).getByText("Применено")).toBeTruthy();
  await fireEvent.keyDown(window, { key: "Escape" });
  await closed();
});

test("vpn_import_close_is_disabled_while_creating", async () => {
  let done!: () => void;
  await mount((path, init) =>
    path === "/api/v2/exits" && init?.method === "POST" ? new Promise<Response>((r) => (done = () => r(new Response(null, { status: 204 })))) : undefined,
  );
  await fireEvent.click(screen.getByRole("button", { name: "+ VPN" }));
  await fireEvent.input(within(drawer()).getByLabelText("Имя"), { target: { value: "Home" } });
  await fireEvent.input(within(drawer()).getByLabelText("Конфигурация"), { target: { value: WG } });
  await fireEvent.click(within(drawer()).getByRole("button", { name: "Создать" }));
  await fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Создать" }));
  await vi.advanceTimersByTimeAsync(0);
  expect((within(drawer()).getAllByRole("button", { name: "Закрыть" })[0] as HTMLButtonElement).disabled).toBe(true);
  await fireEvent.keyDown(window, { key: "Escape" });
  await vi.advanceTimersByTimeAsync(300);
  expect(drawer()).toBeTruthy();
  done();
  // Created: the drawer closes itself.
  await vi.advanceTimersByTimeAsync(0);
  await closed();
});
