import { expect, test } from "vitest";
import { ApiError } from "../server/api";
import { lang } from "../i18n";
import {
  addressKey,
  buildBody,
  checkDomain,
  checkListUrl,
  checkName,
  formatPorts,
  inUseText,
  parseAddress,
  parsePorts,
  serverFieldError,
} from "./destination";

test("addresses_mirror_server_formats", () => {
  for (const ok of ["192.0.2.1", "192.0.2.0/24", "192.0.2.1-192.0.2.9", "2001:db8::1", "2001:db8::/32", "::1", "::ffff:192.0.2.1"]) {
    expect(parseAddress(ok).ok, ok).toBe(true);
  }
  for (const bad of ["", "300.1.1.1", "192.0.2.1/33", "192.0.2", "192.0.2.9-192.0.2.1", "192.0.2.1-2001:db8::1", "2001:db8::/129", "example.com", "1.2.3.4/x", "01.2.3.4", "1::2::3"]) {
    expect(parseAddress(bad).ok, bad).toBe(false);
  }
  expect(parseAddress("192.0.2.1/32")).toEqual({ ok: true, value: "192.0.2.1" });
});

test("ports_parse_like_server", () => {
  expect(parsePorts("")).toEqual({ ok: true, specs: [] });
  expect(parsePorts("443, 8000-8010")).toEqual({ ok: true, specs: [{ One: 443 }, { Range: [8000, 8010] }] });
  for (const bad of ["0", "70000", "9-1", "a", "80-"]) expect(parsePorts(bad).ok, bad).toBe(false);
  expect(formatPorts([{ One: 443 }, { Range: [8000, 8010] }])).toBe("443, 8000-8010");
});

test("domains_and_names", () => {
  expect(checkDomain("Example.com.")).toEqual({ ok: true, value: "example.com" });
  for (const bad of ["localhost", "256.1.1.1", "a..com", "-a.com", "a_b.com", "ab--c.com", "a-.com"]) expect(checkDomain(bad).ok, bad).toBe(false);
  expect(checkDomain("xn--80ak6aa92e.com").ok).toBe(true);
  expect(checkName("  ").ok).toBe(false);
  expect(checkName("x".repeat(101)).ok).toBe(false);
  expect(checkName(" Офис ")).toEqual({ ok: true, value: "Офис" });
});

test("server_texts_map_to_fields_in_russian", () => {
  expect(serverFieldError(new ApiError(422, "Не удалось сохранить: invalid prefix length", undefined, "other", "invalid prefix length"))).toEqual({ field: "values", text: "Неверная длина префикса" });
  expect(serverFieldError(new ApiError(422, "Не удалось сохранить: invalid port range", undefined, "other", "invalid port range"))?.field).toBe("ports");
  expect(serverFieldError(new ApiError(400, "Не удалось сохранить: адрес списка: только HTTPS, порт 443", undefined, "other", "адрес списка: только HTTPS, порт 443"))?.field).toBe("listUrl");
  // Words that merely contain "ip" do not count as an address error.
  expect(serverFieldError(new ApiError(422, "Не удалось сохранить: this router rule is shown but not edited by UniFork", undefined, "other", "this router rule is shown but not edited by UniFork"))).toBeNull();
  expect(serverFieldError(new ApiError(500, "x"))).toBeNull();
  expect(serverFieldError(new Error("invalid port"))).toBeNull();
});

test("in_use_text_lists_destinations", () => {
  const e = new ApiError(409, "x", [2, 9], "in_use");
  expect(inUseText(e, { 2: "Офис" })).toBe("Сначала уберите группу из связей «Куда»: Офис; №9");
  expect(inUseText(new ApiError(409, "x"), {})).toBeNull();
});

test("build_body_keeps_stored_and_never_sends_resolved", () => {
  const entry = (addr: string, origin: "Manual" | "Imported", comment = "") => ({
    value: { Net: { addr, prefix: 32 } }, origin, comment, first_seen: 0, last_confirmed: 0, watch_domain: null,
  });
  const stored = [entry("192.0.2.1", "Manual", "a"), entry("192.0.2.2", "Imported")];
  const form = { name: "X", kind: "Domains" as const, domainsText: "Example.com", addressesText: "", portsText: "", internal: false, listUrl: "", resolversText: "", removed: ["192.0.2.2"] };
  expect(buildBody(form, stored, []).body?.addresses).toEqual([{ value: "192.0.2.1", comment: "a" }]);
  const as = buildBody({ ...form, kind: "Addresses", addressesText: "192.0.2.1\n192.0.2.9", removed: [] }, stored, []).body;
  expect(as?.addresses).toEqual([
    { value: "192.0.2.1", comment: "a", watch_domain: null },
    { value: "192.0.2.9", comment: "", watch_domain: null },
    { value: "192.0.2.2", comment: "", watch_domain: null },
  ]);
  expect(buildBody({ ...form, kind: "Everything" }, stored, []).body?.addresses).toEqual([]);
  expect(buildBody({ ...form, domainsText: "" }, stored, []).errors.values).toBeTruthy();
});

test("server_texts_map_to_fields_in_english", () => {
  lang.set("en");
  expect(serverFieldError(new ApiError(422, "x", undefined, "other", "invalid prefix length"))).toEqual({ field: "values", text: "Invalid prefix length" });
  expect(serverFieldError(new ApiError(422, "x", undefined, "other", "не больше 100 доменов"))).toEqual({ field: "values", text: "At most 100 domains" });
  expect(serverFieldError(new ApiError(400, "x", undefined, "other", "адрес списка: только HTTPS, порт 443"))).toEqual({
    field: "listUrl",
    text: "list address: HTTPS only, port 443, no credentials, query or fragment",
  });
  expect(checkName("")).toEqual({ ok: false, error: "Name: 1 to 100 characters" });
});

test("address_key_matches_spellings_like_the_server", () => {
  expect(addressKey("2001:DB8:0:0::5")).toBe(addressKey("2001:db8::5"));
  expect(addressKey("2001:db8::5/128")).toBe(addressKey("2001:db8::5"));
  expect(addressKey("192.0.2.5/28")).toBe(addressKey("192.0.2.0/28"));
  expect(addressKey("192.0.2.1/32")).toBe(addressKey("192.0.2.1"));
  expect(addressKey("192.0.2.1 - 192.0.2.9")).toBe(addressKey("192.0.2.1-192.0.2.9"));
  expect(addressKey("::ffff:192.0.2.1")).toBe(addressKey("::ffff:c000:201"));
  expect(addressKey("192.0.2.0/28")).not.toBe(addressKey("192.0.2.0/27"));
  expect(addressKey("192.0.2.1")).not.toBe(addressKey("::192.0.2.1"));
  for (const bad of ["", "example.com", "192.0.2.1/33", "192.0.2.9-192.0.2.1"]) expect(addressKey(bad), bad).toBeNull();
});

test("list_url_mirrors_server_check", () => {
  expect(checkListUrl(" https://lists.example.com/a.txt ")).toEqual({ ok: true, value: "https://lists.example.com/a.txt" });
  expect(checkListUrl("https://lists.example.com:443/a").ok).toBe(true);
  for (const bad of [
    "",
    "lists.example.com/a",
    "http://lists.example.com/a",
    "https://lists.example.com:8443/a",
    "https://u:p@lists.example.com/a",
    "https://lists.example.com/a?x",
    "https://lists.example.com/a#x",
    "https://192.0.2.1/a",
    "https://[2001:db8::1]/a",
    "https://localhost/a",
  ]) {
    expect(checkListUrl(bad).ok, bad).toBe(false);
  }
});

test("list_body_keeps_its_domains_and_own_dns_is_checked", () => {
  const form = {
    name: "L", kind: "List" as const, domainsText: "a.example.com", addressesText: "", portsText: "", internal: true,
    listUrl: "https://lists.example.com/a", resolversText: "192.0.2.53", removed: [],
  };
  expect(buildBody(form, [], []).body).toMatchObject({ domains: ["a.example.com"], internal: true, resolvers: ["192.0.2.53"] });
  expect(buildBody({ ...form, resolversText: "192.0.2.0/24" }, [], []).errors.resolvers).toBeTruthy();
  expect(buildBody({ ...form, resolversText: "1\n2\n3\n4\n5\n6".replace(/\d/g, (d) => `192.0.2.${d}`) }, [], []).errors.resolvers).toBeTruthy();
  // Kinds without the own DNS field send the stored resolvers back unchanged.
  expect(buildBody({ ...form, kind: "Everything", resolversText: "bad" }, [], ["192.0.2.53"]).body).toMatchObject({
    resolvers: ["192.0.2.53"],
    internal: false,
  });
});
