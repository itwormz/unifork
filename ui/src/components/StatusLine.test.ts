import { render, screen } from "@testing-library/svelte";
import { expect, test } from "vitest";
import { model } from "../../tests/fixtures/model";
import StatusLine from "./StatusLine.svelte";

test("counts_stale_destinations_and_storage", () => {
  render(StatusLine, { model: model() });
  expect(screen.getByText("Устаревшие адреса: 1")).toBeTruthy();
  expect(screen.getByText("Хранилище: том подключён")).toBeTruthy();
});

test("says_when_there_is_no_volume", () => {
  render(StatusLine, { model: { ...model(), persistent: false } });
  expect(screen.getByText("Хранилище: без тома")).toBeTruthy();
});
