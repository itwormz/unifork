import { fireEvent, render, screen, within } from "@testing-library/svelte";
import { afterEach, expect, test, vi } from "vitest";
import { model } from "../../tests/fixtures/model";
import { ApiError } from "../lib/server/api";
import { current } from "../lib/model/model";
import { routingLock } from "../lib/model/savelock.svelte";
import type { AddressEntry, ApplyItemView, Destination, Model, Preview, RefreshView, VersionDetail, VersionSummary } from "../lib/server/types";
import DestinationOverview from "./DestinationOverview.svelte";
import { overlapping } from "../../tests/fixtures/overlap";
import DestinationSettings from "./DestinationSettings.svelte";
import DomainCheck from "../components/DomainCheck.svelte";

const VERSIONS: VersionSummary[] = [
  { id: 3, created_at: 1_700_000_000, status: { Held: "адресов стало вдвое больше" }, count: 8, added: 5, removed: 1 },
  { id: 2, created_at: 1_699_990_000, status: "Current", count: 4, added: 2, removed: 1 },
  { id: 1, created_at: 1_699_980_000, status: "Previous", count: 3, added: 3, removed: 0 },
];

const net = (addr: string, prefix: number) => ({ Net: { addr, prefix } });
const entry = (addr: string, prefix: number, origin: AddressEntry["origin"], comment = ""): AddressEntry => ({
  value: net(addr, prefix),
  origin,
  comment,
  first_seen: 0,
  last_confirmed: 0,
  watch_domain: null,
});

function fakeApi() {
  return {
    saveDestination: vi.fn(async () => 1),
    saveRouting: vi.fn(async () => {}),
    remove: vi.fn(async () => {}),
    destinationVersions: vi.fn(async (_id: number): Promise<VersionSummary[]> => VERSIONS),
    destinationVersion: vi.fn(
      async (_id: number, vid: number): Promise<VersionDetail> => ({
        id: vid,
        created_at: 0,
        status: "Current",
        entries: [entry("203.0.113.20", 32, { Domain: "video.example.com" }), entry("203.0.113.21", 32, { Domain: "video.example.com" })],
        dropped: [],
        added: [],
        removed: [],
      }),
    ),
    acceptVersion: vi.fn(async (_id: number, _vid: number): Promise<ApplyItemView[]> => []),
    refreshDestination: vi.fn(
      async (_id: number): Promise<RefreshView> => ({ outcome: "unchanged", version: null, reason: null, sync: null }),
    ),
    previewDestination: vi.fn(
      async (): Promise<Preview> => ({ entries: [], dropped: [], errors: [], over_limit: false }),
    ),
    revertDestination: vi.fn(async () => {}),
  };
}

/** The text of every alert on the screen: field errors, footer errors. */
const alerts = () => screen.queryAllByRole("alert").map((a) => a.textContent).join(" | ");
const props = <T extends object>(extra: T) => ({ model: model(), onchanged: () => {}, onclose: () => {}, ...extra });
const save = () => fireEvent.click(screen.getByRole("button", { name: "Сохранить" }));

test("list_requires_https", async () => {
  const api = fakeApi();
  render(DestinationSettings, props({ destinationId: null, api }));
  await fireEvent.input(screen.getByLabelText("Имя"), { target: { value: "Блоклист" } });
  await fireEvent.change(screen.getByLabelText("Тип"), { target: { value: "List" } });
  const url = screen.getByLabelText("Ссылка на список");
  await fireEvent.input(url, { target: { value: "http://lists.example.com/block.txt" } });
  await save();
  expect(alerts()).toContain("https://");
  await fireEvent.click(screen.getByRole("button", { name: "Предпросмотр" }));
  expect(api.saveDestination).not.toHaveBeenCalled();
  expect(api.previewDestination).not.toHaveBeenCalled();

  for (const bad of ["https://lists.example.com:8443/a", "https://user@lists.example.com/a", "https://lists.example.com/a?x=1", "https://192.0.2.1/a", "https://localhost/a"]) {
    await fireEvent.input(url, { target: { value: bad } });
    await save();
    expect(alerts(), bad).not.toBe("");
  }
  expect(api.saveDestination).not.toHaveBeenCalled();

  await fireEvent.input(url, { target: { value: "https://lists.example.com/block.txt" } });
  await save();
  expect(api.saveDestination).toHaveBeenCalledWith(
    null,
    expect.objectContaining({ kind: "List", list_url: "https://lists.example.com/block.txt" }),
  );
});

test("list_preview_shows_dropped_reasons", async () => {
  const api = fakeApi();
  const entries = Array.from({ length: 25 }, (_, i) => entry(`198.51.100.${i + 1}`, 32, { List: { domain: null } }));
  api.previewDestination.mockResolvedValueOnce({
    entries,
    dropped: [
      { value: "10.0.0.1", origin: { List: { domain: null } }, reason: "Private" },
      { value: "10.0.0.2", origin: { List: { domain: null } }, reason: "Private" },
      { value: "not a line", origin: { List: { domain: null } }, reason: "Unparsable" },
    ],
    errors: ["домен a.example.com: таймаут"],
    over_limit: true,
  });
  render(DestinationSettings, props({ destinationId: 4, api }));
  await fireEvent.click(screen.getByRole("button", { name: "Предпросмотр" }));
  const block = await screen.findByTestId("preview");
  expect(api.previewDestination).toHaveBeenCalledWith(
    expect.objectContaining({ kind: "List", list_url: "https://lists.example.com/list.txt" }),
  );
  expect(within(block).getByText("Адресов: 25")).toBeTruthy();
  // The first 20 are listed, the rest counted.
  expect(within(block).getByText("198.51.100.20")).toBeTruthy();
  expect(within(block).queryByText("198.51.100.21")).toBeNull();
  expect(within(block).getByText("и ещё 5")).toBeTruthy();
  expect(block.textContent).toContain("частный адрес: 2");
  expect(block.textContent).toContain("10.0.0.1, 10.0.0.2");
  expect(block.textContent).toContain("не адрес и не домен: 1");
  expect(block.textContent).toContain("домен a.example.com: таймаут");
  expect(block.textContent).toContain("2048");
});

test("own_dns_saved_as_resolvers", async () => {
  const api = fakeApi();
  render(DestinationSettings, props({ destinationId: 3, api }));
  const dns = screen.getByLabelText("Свой DNS");
  await fireEvent.input(dns, { target: { value: "192.0.2.53\nresolver.example.com" } });
  await save();
  expect(alerts()).toContain("resolver.example.com");
  expect(api.saveDestination).not.toHaveBeenCalled();

  await fireEvent.input(dns, { target: { value: "192.0.2.53\n2001:db8::53\n" } });
  await save();
  expect(api.saveDestination).toHaveBeenCalledWith(3, expect.objectContaining({ resolvers: ["192.0.2.53", "2001:db8::53"] }));

  // Empty means the default DNS.
  await fireEvent.input(dns, { target: { value: "" } });
  await save();
  expect(api.saveDestination).toHaveBeenLastCalledWith(3, expect.objectContaining({ resolvers: [] }));
});

test("versions_list_statuses", async () => {
  const api = fakeApi();
  render(DestinationSettings, props({ destinationId: 3, api }));
  const list = await screen.findByTestId("versions");
  const rows = within(list).getAllByRole("listitem");
  expect(rows).toHaveLength(3);
  expect(rows[0].textContent).toContain("ждёт подтверждения: адресов стало вдвое больше");
  expect(rows[0].textContent).toContain("8 адресов");
  expect(rows[0].textContent).toContain("+5 / −1");
  expect(rows[1].textContent).toContain("текущая");
  expect(rows[2].textContent).toContain("прошлая");
  expect(within(rows[0]).getByRole("button", { name: "Подтвердить" })).toBeTruthy();
  expect(within(rows[1]).queryByRole("button", { name: /Подтвердить|Откатить/ })).toBeNull();
  expect(within(rows[2]).getByRole("button", { name: "Откатить сюда" })).toBeTruthy();
  expect(within(screen.getByTestId("addresses")).getByText("Найдено: 4")).toBeTruthy();

  // A click shows the version's addresses.
  const toggle = within(rows[1]).getByRole("button", { expanded: false });
  await fireEvent.click(toggle);
  expect(api.destinationVersion).toHaveBeenCalledWith(3, 2);
  await vi.waitFor(() => expect(within(rows[1]).getByText("203.0.113.21")).toBeTruthy());
  expect(toggle.getAttribute("aria-expanded")).toBe("true");
});

test("versions_load_error_is_visible", async () => {
  const api = fakeApi();
  api.destinationVersions.mockRejectedValue(new ApiError(0, "Нет связи с роутером"));
  render(DestinationSettings, props({ destinationId: 3, api }));
  const block = screen.getByTestId("addresses");
  await vi.waitFor(() => expect(within(block).getByRole("alert").textContent).toContain("Нет связи с роутером"));
  expect(block.textContent).not.toContain("—");
});

test("rollback_shows_per_item_result", async () => {
  const api = fakeApi();
  const m: Model = model();
  // The destination has a draft: the rollback goes through accept and the sync skips the rule.
  const video = m.destinations[2];
  video.draft = { Upsert: { ...video.applied!, name: "Видео HD" } };
  api.acceptVersion.mockResolvedValueOnce([
    { id: "destination:3", result: "skipped", reason: "есть черновик — обновится при применении" },
  ]);
  const onchanged = vi.fn();
  render(DestinationSettings, { model: m, destinationId: 3, api, onchanged, onclose: () => {} });
  const list = await screen.findByTestId("versions");
  const previous = within(list).getAllByRole("listitem")[2];

  // Cancel leaves everything as it was.
  await fireEvent.click(within(previous).getByRole("button", { name: "Откатить сюда" }));
  await fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Отмена" }));
  expect(api.acceptVersion).not.toHaveBeenCalled();

  await fireEvent.click(within(previous).getByRole("button", { name: "Откатить сюда" }));
  const dialog = screen.getByRole("dialog");
  expect(dialog.textContent).toContain("3 адреса");
  await fireEvent.click(within(dialog).getByRole("button", { name: "Откатить" }));
  expect(api.acceptVersion).toHaveBeenCalledWith(3, 1);

  const result = await screen.findByTestId("accept-result");
  // The rule is titled by the drafted name, as the queue does.
  expect(result.textContent).toContain("Куда «Видео HD»");
  const item = result.querySelector(".result.skipped");
  expect(item?.textContent).toContain("Пропущено");
  expect(item?.textContent).toContain("есть черновик — обновится при применении");
  await vi.waitFor(() => expect(onchanged).toHaveBeenCalled());
  expect(api.destinationVersions).toHaveBeenCalledTimes(2);
});

test("rollback_to_other_config_is_explained", async () => {
  const api = fakeApi();
  api.acceptVersion.mockRejectedValueOnce(
    new ApiError(409, "Конфликт: данные изменились, обновите страницу", undefined, "other", "версия от другой конфигурации"),
  );
  render(DestinationSettings, props({ destinationId: 3, api }));
  const list = await screen.findByTestId("versions");
  await fireEvent.click(within(list).getByRole("button", { name: "Подтвердить" }));
  await fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Подтвердить" }));
  await vi.waitFor(() => expect(screen.getByTestId("accept-error").textContent).toContain("прежних настроек"));
});

test("list_save_keeps_domains_and_internal", async () => {
  const api = fakeApi();
  const m = model();
  const list = m.destinations[3].applied!;
  list.domains = ["extra.example.com"];
  list.internal = true;
  render(DestinationSettings, { model: m, destinationId: 4, api, onchanged: () => {}, onclose: () => {} });
  expect((screen.getByRole("checkbox", { name: /Внутренн/ }) as HTMLInputElement).checked).toBe(true);
  await fireEvent.input(screen.getByLabelText("Имя"), { target: { value: "Список 2" } });
  await save();
  expect(api.saveDestination).toHaveBeenCalledWith(
    4,
    expect.objectContaining({ name: "Список 2", kind: "List", domains: ["extra.example.com"], internal: true }),
  );
});

test("retyped_address_keeps_comment", async () => {
  const api = fakeApi();
  const m = model();
  m.destinations[0].addresses = [
    entry("2001:db8::5", 128, "Manual", "v6"),
    entry("192.0.2.0", 28, "Manual", "net"),
    entry("192.0.2.100", 32, "Manual", "host"),
  ];
  render(DestinationSettings, { model: m, destinationId: 1, api, onchanged: () => {}, onclose: () => {} });
  await fireEvent.input(screen.getByLabelText("Значения"), {
    target: { value: "2001:DB8:0:0::5\n192.0.2.5/28\n192.0.2.100/32" },
  });
  await save();
  expect(api.saveDestination).toHaveBeenCalledWith(
    1,
    expect.objectContaining({
      addresses: [
        { value: "2001:DB8:0:0::5", comment: "v6", watch_domain: null },
        { value: "192.0.2.5/28", comment: "net", watch_domain: null },
        { value: "192.0.2.100", comment: "host", watch_domain: null },
      ],
    }),
  );
});

test("version_buttons_locked_while_marked_for_deletion", async () => {
  const api = fakeApi();
  const m = model();
  m.destinations[2].draft = "Delete";
  render(DestinationSettings, { model: m, destinationId: 3, api, onchanged: () => {}, onclose: () => {} });
  const list = await screen.findByTestId("versions");
  const accept = within(list).getByRole("button", { name: "Подтвердить" }) as HTMLButtonElement;
  const rollback = within(list).getByRole("button", { name: "Откатить сюда" }) as HTMLButtonElement;
  const refresh = screen.getByRole("button", { name: "Обновить сейчас" }) as HTMLButtonElement;
  expect([accept.disabled, rollback.disabled, refresh.disabled]).toEqual([true, true, true]);
  await fireEvent.click(rollback);
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(api.acceptVersion).not.toHaveBeenCalled();
});

test("preview_cleared_when_internal_or_own_dns_changes", async () => {
  const api = fakeApi();
  render(DestinationSettings, props({ destinationId: 4, api }));
  const run = () => fireEvent.click(screen.getByRole("button", { name: "Предпросмотр" }));
  await run();
  await screen.findByTestId("preview");
  await fireEvent.click(screen.getByRole("checkbox", { name: /Внутренн/ }));
  expect(screen.queryByTestId("preview")).toBeNull();

  await run();
  await screen.findByTestId("preview");
  await fireEvent.input(screen.getByLabelText("Свой DNS"), { target: { value: "192.0.2.53" } });
  expect(screen.queryByTestId("preview")).toBeNull();

  await run();
  await screen.findByTestId("preview");
  expect(api.previewDestination).toHaveBeenLastCalledWith(
    expect.objectContaining({ internal: true, resolvers: ["192.0.2.53"] }),
  );
  await fireEvent.input(screen.getByLabelText("Ссылка на список"), { target: { value: "https://lists.example.com/b.txt" } });
  expect(screen.queryByTestId("preview")).toBeNull();
});

// DomainCheck: the editor's per-domain DNS answer.
afterEach(() => vi.useRealTimers());

const domainEntry = (domain: string, addr: string) => entry(addr, 32, { Domain: domain });
const checkProps = (domainsText: string, api: { previewDestination: unknown }) => ({
  domainsText,
  resolversText: "",
  internal: false,
  api: api as never,
});

test("domain_check_debounces_and_drops_stale_answers", async () => {
  vi.useFakeTimers();
  const answers: ((p: Preview) => void)[] = [];
  const api = { previewDestination: vi.fn(() => new Promise<Preview>((r) => answers.push(r))) };
  const { rerender, unmount } = render(DomainCheck, checkProps("a.example.com", api));
  await rerender(checkProps("a.example.com\nb.example.com", api));
  await vi.advanceTimersByTimeAsync(300);
  await rerender(checkProps("b.example.com", api));
  await vi.advanceTimersByTimeAsync(499);
  expect(api.previewDestination).not.toHaveBeenCalled();
  expect(screen.getByText("проверяю…")).toBeTruthy();
  await vi.advanceTimersByTimeAsync(1);
  expect(api.previewDestination).toHaveBeenCalledOnce();
  expect(api.previewDestination).toHaveBeenLastCalledWith(
    expect.objectContaining({ kind: "Domains", domains: ["b.example.com"], resolvers: [], internal: false }),
  );
  // A second change while the first answer is out: the first answer is stale.
  await rerender(checkProps("c.example.com", api));
  await vi.advanceTimersByTimeAsync(500);
  expect(api.previewDestination).toHaveBeenCalledTimes(2);
  answers[1]({ entries: [domainEntry("c.example.com", "203.0.113.3")], dropped: [], errors: [], over_limit: false });
  await vi.advanceTimersByTimeAsync(0);
  answers[0]({ entries: [domainEntry("b.example.com", "203.0.113.2")], dropped: [], errors: [], over_limit: false });
  await vi.advanceTimersByTimeAsync(0);
  expect(screen.getByText("203.0.113.3")).toBeTruthy();
  expect(screen.queryByText("203.0.113.2")).toBeNull();
  expect(screen.queryByText("проверяю…")).toBeNull();
  unmount();
});

test("domain_check_clears_its_timer_on_unmount", async () => {
  vi.useFakeTimers();
  const api = { previewDestination: vi.fn(async (): Promise<Preview> => ({ entries: [], dropped: [], errors: [], over_limit: false })) };
  const { rerender, unmount } = render(DomainCheck, checkProps("a.example.com", api));
  await rerender(checkProps("b.example.com", api));
  unmount();
  await vi.advanceTimersByTimeAsync(1000);
  expect(api.previewDestination).not.toHaveBeenCalled();
});

test("domain_check_shows_addresses_errors_and_empty_per_domain", async () => {
  vi.useFakeTimers();
  const api = {
    previewDestination: vi.fn(
      async (): Promise<Preview> => ({
        entries: [domainEntry("a.example.com", "203.0.113.1"), domainEntry("a.example.com", "203.0.113.2")],
        dropped: [],
        errors: ["c.example.com: таймаут"],
        over_limit: false,
      }),
    ),
  };
  const { rerender } = render(DomainCheck, checkProps("", api));
  // The bad line is skipped; the form marks it.
  await rerender(checkProps("a.example.com\nb.example.com\nc.example.com\nnot a domain", api));
  await vi.advanceTimersByTimeAsync(500);
  const items = screen.getAllByTestId("domain-check-row");
  expect(items).toHaveLength(3);
  expect(items[0].textContent).toContain("a.example.com");
  expect(items[0].textContent).toContain("203.0.113.1");
  expect(items[0].textContent).toContain("203.0.113.2");
  expect(items[1].textContent).toContain("пусто");
  expect(items[2].textContent).toContain("таймаут");
  expect(items[2].textContent).not.toContain("пусто");
});

test("domain_check_keeps_errors_that_match_no_domain", async () => {
  vi.useFakeTimers();
  const api = {
    previewDestination: vi.fn(
      async (): Promise<Preview> => ({ entries: [], dropped: [], errors: ["a.example.com.evil: таймаут"], over_limit: false }),
    ),
  };
  const { rerender } = render(DomainCheck, checkProps("", api));
  await rerender(checkProps("a.example.com", api));
  await vi.advanceTimersByTimeAsync(500);
  const row = screen.getByTestId("domain-check-row");
  expect(row.textContent).toContain("пусто");
  expect(row.textContent).not.toContain("таймаут");
  expect(screen.getByTestId("domain-check-other").textContent).toContain("a.example.com.evil: таймаут");
});

test("domain_check_runs_on_open", async () => {
  vi.useFakeTimers();
  const api = { previewDestination: vi.fn(async (): Promise<Preview> => ({ entries: [], dropped: [], errors: [], over_limit: false })) };
  const { unmount } = render(DomainCheck, checkProps("a.example.com\nb.example.com", api));
  await vi.advanceTimersByTimeAsync(499);
  expect(api.previewDestination).not.toHaveBeenCalled();
  await vi.advanceTimersByTimeAsync(1);
  expect(api.previewDestination).toHaveBeenCalledOnce();
  expect(api.previewDestination).toHaveBeenCalledWith(expect.objectContaining({ domains: ["a.example.com", "b.example.com"] }));
  unmount();
});

test("idn_domain_matches_result", async () => {
  vi.useFakeTimers();
  const api = {
    previewDestination: vi.fn(
      async (): Promise<Preview> => ({
        entries: [domainEntry("xn--e1afmkfd.example", "203.0.113.7")],
        dropped: [],
        errors: ["xn--80a1acny.example: таймаут"],
        over_limit: false,
      }),
    ),
  };
  render(DomainCheck, checkProps("пример.example\nпочта.example", api));
  await vi.advanceTimersByTimeAsync(500);
  const rows = screen.getAllByTestId("domain-check-row");
  expect(rows[0].textContent).toContain("пример.example");
  expect(rows[0].textContent).toContain("203.0.113.7");
  expect(rows[1].textContent).toContain("таймаут");
  expect(screen.queryByTestId("domain-check-other")).toBeNull();
});

test("prefix_domain_not_matched", async () => {
  vi.useFakeTimers();
  const api = {
    previewDestination: vi.fn(
      async (): Promise<Preview> => ({
        entries: [domainEntry("a.com.evil.example", "203.0.113.9")],
        dropped: [],
        errors: ["a.com.evil.example: таймаут"],
        over_limit: false,
      }),
    ),
  };
  render(DomainCheck, checkProps("a.com", api));
  await vi.advanceTimersByTimeAsync(500);
  const row = screen.getByTestId("domain-check-row");
  expect(row.textContent).not.toContain("203.0.113.9");
  expect(row.textContent).not.toContain("таймаут");
  expect(row.textContent).toContain("пусто");
});

test("domain_check_waiting_shows_one_placeholder_row_per_domain", async () => {
  vi.useFakeTimers();
  const api = { previewDestination: vi.fn(() => new Promise<Preview>(() => {})) };
  const { container } = render(DomainCheck, checkProps("a.example.com\nb.example.com\nb.example.com", api));
  await vi.advanceTimersByTimeAsync(0);
  // Two different domains, two rows of the answer's row height; no loading line of another height.
  expect(container.querySelectorAll(".skeleton .block")).toHaveLength(2);
  expect(container.querySelector("p.hint")).toBeNull();
  vi.useRealTimers();
});

test("domain_check_section_is_there_before_any_check", () => {
  // Reserved: the answer arriving later pushes nothing below it.
  render(DomainCheck, checkProps("", { previewDestination: vi.fn() }));
  expect(screen.getByRole("heading", { name: "Адреса доменов" })).toBeTruthy();
  expect(screen.getByText("Введите домены: здесь появятся их адреса")).toBeTruthy();
});

test("version_entries_loading_is_a_placeholder_of_the_list_size", async () => {
  const api = fakeApi();
  api.destinationVersion.mockImplementation(() => new Promise<never>(() => {}));
  const { container } = render(DestinationSettings, props({ destinationId: 3, api }));
  const rows = await within(await screen.findByTestId("versions")).findAllByRole("listitem");
  await fireEvent.click(within(rows[1]).getByRole("button", { expanded: false }));
  const blocks = rows[1].querySelectorAll(".skeleton .block");
  expect(blocks).toHaveLength(Math.min(VERSIONS[1].count, 14));
  expect(rows[1].querySelector("p.hint")).toBeNull();
  void container;
});

// The links of the Overview tab: every action saves at once, through the same
// helper as the map (the lock, the error text and the re-read behave the same).

const mountOverview = (m: Model = model(), id = 1) => {
  const entry = m.destinations.find((s) => current(s)?.id === id)!;
  const api = fakeApi();
  const onchanged = vi.fn(async () => true);
  render(DestinationOverview, { model: m, entry, d: current(entry)!, api, onchanged } as never);
  return { api, onchanged };
};
const control = (name: string) => screen.getByRole("button", { name }) as HTMLButtonElement;

test("overview_tells_each_overlap_and_opens_the_other_side", async () => {
  const m = overlapping();
  const entry = m.destinations.find((s) => current(s)?.id === 3)!;
  const onopen = vi.fn();
  render(DestinationOverview, { model: m, entry, d: current(entry)!, api: fakeApi(), onchanged: vi.fn(), onopen } as never);
  const note = screen.getByRole("note");
  expect(within(note).getByText("Пересекается с «Офис»")).toBeTruthy();
  expect(within(note).getByText("Laptop — здесь через сеть LAN, там как устройство")).toBeTruthy();
  expect(within(note).getByText(/UniFi не гарантирует порядок правил/)).toBeTruthy();
  await fireEvent.click(within(note).getByRole("button", { name: "Открыть «Офис»" }));
  expect(onopen).toHaveBeenCalledWith("destination:1");
});

test("overview_without_overlaps_has_no_notice", () => {
  mountOverview(model(), 3);
  expect(screen.queryByRole("note")).toBeNull();
});

test("overview_lists_each_domain_on_its_line_and_the_update_time_apart", () => {
  const m = model();
  const d = m.destinations[0].applied!;
  d.kind = "Domains";
  d.domains = ["a.example", "b.example", "c.example", "d.example", "e.example", "f.example"];
  m.destinations[0].freshness = { last_success: 1_800_000_000, stale: false, last_error: null, held: false, domain_moved: [] };
  mountOverview(m);
  const row = screen.getByText("Источник").parentElement!;
  expect([...row.querySelectorAll(".item")].map((e) => e.textContent)).toEqual(d.domains.slice(0, 5));
  expect(within(row).getByRole("button", { name: "ещё 1" })).toBeTruthy();
  expect(screen.getByText("Адресов").parentElement!.querySelector(".value")!.textContent!.trim()).toMatch(/^\d+$/);
  expect(screen.getByText("Обновлено")).toBeTruthy();
});
const twoExits = () => {
  const m = model();
  m.destinations[0].applied!.exits = ["vpn1", "vpn2"];
  return m;
};

afterEach(() => {
  routingLock.busy = false;
  routingLock.stale = false;
});

test("overview_removes_a_group_at_once", async () => {
  const { api, onchanged } = mountOverview();
  await fireEvent.click(control("Убрать связь с «Телефоны»"));
  await vi.waitFor(() => expect(api.saveRouting).toHaveBeenCalled());
  expect(api.saveRouting).toHaveBeenCalledWith(1, { groups: [], exits: ["vpn1"], enabled: true, kill_switch: false });
  await vi.waitFor(() => expect(onchanged).toHaveBeenCalled());
});

test("overview_adds_a_group_at_once", async () => {
  const { api } = mountOverview();
  // Only the group not linked is offered.
  const options = (name: string) => [...(screen.getByLabelText(name) as HTMLSelectElement).options].map((o) => o.value);
  expect(options("+ Добавить")).toEqual(["", "2"]);
  await fireEvent.change(screen.getByLabelText("+ Добавить"), { target: { value: "2" } });
  await vi.waitFor(() => expect(api.saveRouting).toHaveBeenCalled());
  expect(api.saveRouting).toHaveBeenCalledWith(1, { groups: [1, 2], exits: ["vpn1"], enabled: true, kill_switch: false });
});

test("overview_reorders_exits_at_once", async () => {
  const { api } = mountOverview(twoExits());
  expect(control("Выше: Рабочий").disabled).toBe(true);
  await fireEvent.click(control("Ниже: Рабочий"));
  await vi.waitFor(() => expect(api.saveRouting).toHaveBeenCalled());
  expect(api.saveRouting).toHaveBeenCalledWith(1, { groups: [1], exits: ["vpn2", "vpn1"], enabled: true, kill_switch: false });
});

test("overview_reorders_exits_by_dragging_a_row", async () => {
  const { api } = mountOverview(twoExits());
  const rows = within(screen.getByRole("list", { name: "Через что, по порядку" })).getAllByRole("listitem");
  await fireEvent.dragStart(rows[1]);
  await fireEvent.dragOver(rows[0]);
  await fireEvent.drop(rows[0]);
  await vi.waitFor(() => expect(api.saveRouting).toHaveBeenCalled());
  expect(api.saveRouting).toHaveBeenCalledWith(1, { groups: [1], exits: ["vpn2", "vpn1"], enabled: true, kill_switch: false });
});

test("overview_removes_an_exit_at_once", async () => {
  const { api } = mountOverview();
  await fireEvent.click(control("Убрать: Рабочий"));
  await vi.waitFor(() => expect(api.saveRouting).toHaveBeenCalled());
  expect(api.saveRouting).toHaveBeenCalledWith(1, { groups: [1], exits: [], enabled: true, kill_switch: false });
});

test("overview_offers_wan_only_as_the_single_exit", () => {
  mountOverview(model(), 4);
  expect(screen.queryByLabelText("+ Добавить выход")).toBeNull();
});

test("overview_link_controls_follow_the_routing_lock", async () => {
  mountOverview(twoExits());
  const controls = () => [
    screen.getByLabelText("+ Добавить"),
    screen.getByRole("button", { name: "Убрать связь с «Телефоны»" }),
    screen.getByRole("button", { name: "Убрать: Рабочий" }),
    screen.getByRole("button", { name: "Ниже: Рабочий" }),
    screen.getByRole("button", { name: "Выше: Backup" }),
  ] as HTMLInputElement[];
  expect(controls().every((c) => !c.disabled)).toBe(true);
  expect(screen.queryByTestId("lock-reason")).toBeNull();
  routingLock.busy = true;
  await vi.waitFor(() => expect(controls().every((c) => c.disabled)).toBe(true));
  expect(screen.getByTestId("lock-reason").textContent).toBe("Подождите: предыдущее изменение ещё сохраняется");
  routingLock.busy = false;
  await vi.waitFor(() => expect(controls().every((c) => !c.disabled)).toBe(true));
  routingLock.stale = true;
  await vi.waitFor(() => expect(controls().every((c) => c.disabled)).toBe(true));
  expect(screen.getByTestId("lock-reason").textContent).toBe("Модель не обновилась — подождите обновления");
});

test("overview_save_failure_shows_the_error", async () => {
  const m = model();
  const entry = m.destinations[0];
  const api = fakeApi();
  api.saveRouting.mockRejectedValueOnce(new ApiError(422, "Не удалось сохранить: WAN can only be the only exit", undefined, "other", "WAN can only be the only exit"));
  render(DestinationOverview, { model: m, entry, d: current(entry)!, api, onchanged: vi.fn(async () => true) } as never);
  await fireEvent.click(control("Убрать связь с «Телефоны»"));
  await vi.waitFor(() => expect(api.saveRouting).toHaveBeenCalled());
  expect((await screen.findByRole("alert")).textContent).toContain("WAN can only be the only exit");
  expect(routingLock.busy).toBe(false);
});

test("overview_holds_the_lock_until_the_model_is_read", async () => {
  const m = model();
  const entry = m.destinations[0];
  const api = fakeApi();
  let read!: (ok: boolean) => void;
  const onchanged = vi.fn(() => new Promise<boolean>((r) => (read = r)));
  render(DestinationOverview, { model: m, entry, d: current(entry)!, api, onchanged } as never);
  await fireEvent.click(control("Убрать связь с «Телефоны»"));
  await vi.waitFor(() => expect(api.saveRouting).toHaveBeenCalled());
  expect(routingLock.busy).toBe(true);
  read(false);
  await vi.waitFor(() => expect(routingLock.busy).toBe(false));
  // The save went through but the model is old: the next edit would build on it.
  expect(routingLock.stale).toBe(true);
});

test("read_only_destination_has_no_link_edits", () => {
  const m = model();
  m.destinations[1].applied!.read_only = "rule-7";
  mountOverview(m, 2);
  expect(screen.getByText(/UniFork его не меняет/)).toBeTruthy();
  // Nothing can be saved: the controls are there but disabled, the links stay readable.
  expect(control("Убрать связь с «Все устройства»").disabled).toBe(true);
  expect(control("Убрать: Рабочий").disabled).toBe(true);
  expect((screen.getByLabelText("+ Добавить") as HTMLSelectElement).disabled).toBe(true);
});

test("destination_marked_for_deletion_has_no_link_edits", () => {
  const m = model();
  m.destinations[0].draft = "Delete";
  const entry = m.destinations[0];
  const api = fakeApi();
  render(DestinationOverview, { model: m, entry, d: current(entry)!, api, onchanged: vi.fn(async () => true) } as never);
  expect(control("Убрать связь с «Телефоны»").disabled).toBe(true);
  expect(control("Убрать: Рабочий").disabled).toBe(true);
  expect((screen.getByLabelText("+ Добавить") as HTMLSelectElement).disabled).toBe(true);
});

// Reverting one destination's draft from the Overview tab.

test("overview_upsert_draft_offers_undo", async () => {
  const { api, onchanged } = mountOverview(model(), 5); // never applied: an Upsert draft
  await fireEvent.click(control("Отменить изменения"));
  expect(api.revertDestination).toHaveBeenCalledWith(5);
  await vi.waitFor(() => expect(onchanged).toHaveBeenCalled());
});

test("overview_delete_draft_offers_keep", async () => {
  const m = model();
  m.destinations[0].draft = "Delete";
  const { api, onchanged } = mountOverview(m, 1);
  await fireEvent.click(control("Не удалять"));
  expect(api.revertDestination).toHaveBeenCalledWith(1);
  await vi.waitFor(() => expect(onchanged).toHaveBeenCalled());
});

test("overview_applied_destination_has_no_undo", () => {
  mountOverview(); // destination 1: draft null
  expect(screen.queryByRole("button", { name: "Отменить изменения" })).toBeNull();
  expect(screen.queryByRole("button", { name: "Не удалять" })).toBeNull();
});

// The inert warning: a destination without «Кто» or «Через что» never reaches the router.

test("overview_warns_when_groups_are_missing", () => {
  const m = model();
  m.destinations[0].applied!.groups = [];
  mountOverview(m, 1);

  expect(screen.getByText("Не попадёт в роутер: нет «Кто»")).toBeTruthy();
  // destination 1 has a live rule: applying will delete it.
  expect(screen.getByText("Правило будет удалено из роутера при применении")).toBeTruthy();
});

test("overview_warns_when_exits_are_missing", () => {
  const m = model();
  m.destinations[0].applied!.exits = [];
  mountOverview(m, 1);

  expect(screen.getByText("Не попадёт в роутер: нет «Через что»")).toBeTruthy();
  expect(screen.getByText("Правило будет удалено из роутера при применении")).toBeTruthy();
});

test("overview_inert_warning_follows_the_draft", () => {
  const m = model();
  m.destinations[0].draft = { Upsert: { ...m.destinations[0].applied!, groups: [] } };
  mountOverview(m, 1);
  expect(screen.getByText("Не попадёт в роутер: нет «Кто»")).toBeTruthy();
});

test("overview_no_warning_for_a_destination_marked_for_deletion", () => {
  const m = model();
  m.destinations[0].applied!.groups = [];
  m.destinations[0].draft = "Delete";
  mountOverview(m, 1);

  expect(screen.queryByText(/Не попадёт в роутер/)).toBeNull();
});

test("overview_inert_without_a_live_rule_has_no_deletion_line", () => {
  const m = model();
  m.destinations[4].draft = { Upsert: { ...(m.destinations[4].draft as { Upsert: Destination }).Upsert, groups: [] } };
  mountOverview(m, 5); // never applied: rule_id is null

  expect(screen.getByText("Не попадёт в роутер: нет «Кто»")).toBeTruthy();
  expect(screen.queryByText("Правило будет удалено из роутера при применении")).toBeNull();
});

test("overview_shows_no_warning_when_routable", () => {
  mountOverview(); // destination 1: one group, one exit
  expect(screen.queryByText(/Не попадёт в роутер/)).toBeNull();
  expect(screen.queryByText(/Правило будет удалено/)).toBeNull();
});

test("overview_read_only_destination_has_no_undo", () => {
  const m = model();
  m.destinations[0].applied!.read_only = "rule-7";
  m.destinations[0].draft = { Upsert: { ...m.destinations[0].applied!, enabled: false } };
  mountOverview(m, 1);
  expect(screen.queryByRole("button", { name: "Отменить изменения" })).toBeNull();
});

test("overview_undo_failure_shows_the_server_text", async () => {
  const m = model();
  m.destinations[0].draft = "Delete";
  const entry = m.destinations[0];
  const api = fakeApi();
  api.revertDestination.mockRejectedValueOnce(new ApiError(404, "Не найдено"));
  render(DestinationOverview, { model: m, entry, d: current(entry)!, api, onchanged: vi.fn(async () => true) } as never);
  await fireEvent.click(control("Не удалять"));
  await vi.waitFor(() => expect(screen.getByRole("alert").textContent).toContain("Не найдено"));
  expect(api.revertDestination).toHaveBeenCalledTimes(1);
});

// The «Адреса» section: what the router rule holds now, grouped by source.

/** A Domains destination whose applied_addresses are set to `rows`. */
const domainsModel = (domains: string[], rows: AddressEntry[]): Model => {
  const m = model();
  const e = m.destinations.find((s) => current(s)?.id === 3)!;
  e.applied!.domains = domains;
  e.applied_addresses = rows;
  return m;
};
const section = () => screen.getByRole("heading", { name: "Адреса" }).closest("section")!;

test("overview_groups_addresses_by_domain_in_dest_order", () => {
  const m = domainsModel(["b.example.com", "a.example.com"], [
    entry("192.0.2.1", 32, { Domain: "a.example.com" }),
    entry("198.51.100.1", 32, { Domain: "b.example.com" }),
    entry("192.0.2.2", 32, { List: { domain: null } }),
    entry("192.0.2.3", 32, "Manual"),
  ]);
  mountOverview(m, 3);
  const heads = [...section().querySelectorAll("h4")].map((h) => h.textContent);
  expect(heads).toEqual(["b.example.com", "a.example.com", "Из списка", "Вручную"]);
});

test("overview_more_button_expands_a_group_after_ten", async () => {
  const many = Array.from({ length: 13 }, (_, i) => entry(`192.0.2.${i + 1}`, 32, { Domain: "x.example.com" }));
  mountOverview(domainsModel(["x.example.com"], many), 3);
  const block = section();
  expect(within(block).getByText("192.0.2.10")).toBeTruthy();
  expect(within(block).queryByText("192.0.2.11")).toBeNull();
  await fireEvent.click(within(block).getByRole("button", { name: "ещё 3" }));
  expect(within(block).getByText("192.0.2.13")).toBeTruthy();
  await fireEvent.click(within(block).getByRole("button", { name: "Свернуть" }));
  expect(within(block).queryByText("192.0.2.11")).toBeNull();
});

test("overview_empty_applied_addresses_shows_the_hint", () => {
  mountOverview(domainsModel(["a.example.com"], []), 3);
  expect(within(section()).getByText("Адреса появятся после применения")).toBeTruthy();
});

test("overview_domain_without_addresses_shows_a_muted_row", () => {
  const m = domainsModel(["has.example.com", "none.example.com"], [entry("192.0.2.1", 32, { Domain: "has.example.com" })]);
  mountOverview(m, 3);
  expect(within(section()).getByText("адресов нет")).toBeTruthy();
});

test("settings_shows_how_many_addresses_are_in_the_rule", () => {
  const m = domainsModel(["a.example.com"], [
    entry("192.0.2.1", 32, { Domain: "a.example.com" }),
    entry("198.51.100.1", 32, { Domain: "a.example.com" }),
  ]);
  render(DestinationSettings, props({ destinationId: 3, api: fakeApi(), model: m }));
  expect(screen.getByText("Сейчас в правиле: 2 адреса")).toBeTruthy();
});

